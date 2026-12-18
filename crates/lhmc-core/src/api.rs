use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use rust_embed::Embed;
use lhmc_db::{
    CreateProfileInput, CreateStorageSource, Database, DbError, GenreCount, KidsParentalStatus,
    MediaQueryFilter, MediaSegment, MediaSegmentInput, MusicAlbumSummary, ParentalPinState,
    PlaylistSummary, ProfilePlaylistsResponse, ProfileRecord, TrackPreferencesUpsert,
    UpdateProfileInput, UserRatingUpsert, VideoAnalysisRecord, WatchProgressUpsert,
};
use lhmc_discovery::PairingInfo;
use lhmc_metadata::{audio_tag, epub, MediaCacheManager};
use lhmc_scanner::probe as ffprobe_runner;
use lhmc_scanner::watcher::LibraryWatcher;
use lhmc_scanner::MediaScanner;
use lhmc_transcode::{
    detect_end_credits_blackdetect, detect_intro_outro_by_audio, detect_segments_from_chapters,
    detect_video_crop, extract_embedded_subtitle, extract_mkv_fonts, mime_for_path,
    negotiate_playback, parse_stream_tracks, srt_to_webvtt, stream_file_with_options,
    stream_file_with_range, ClientCapabilities, HardwareCapabilities, PlaybackDecision,
    PlaybackMode, SubtitleDeliveryMode, TranscodeManager,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::{error, info};

use crate::artwork_job::{
    embed_item_audio_covers, fetch_single_item_blocking, ArtworkJobManager, ArtworkJobStatus,
    AudioEmbedSummary, BatchArtworkRequest, SingleFetchResult,
};
use crate::metrics::ServerMetrics;

#[derive(Embed)]
#[folder = "../../apps/lhmc_web/dist"]
struct EmbeddedWebAssets;

const PARENT_SESSION_COOKIE: &str = "lhmc_parent_session";
const PARENT_SESSION_TTL: Duration = Duration::from_secs(12 * 3600);

#[derive(Default)]
struct ParentAuthInner {
    pin_failures: u32,
    locked_until: Option<Instant>,
    sessions: HashMap<String, Instant>,
}

/// Manages server-side Parent PIN brute-force rate limiting and short-lived parent auth sessions
/// (active automatically whenever a Kids profile + PIN exist, zero friction otherwise!).
#[derive(Clone, Default)]
pub struct ParentAuthState {
    inner: Arc<StdMutex<ParentAuthInner>>,
}

impl ParentAuthState {
    pub fn new() -> Self {
        Self::default()
    }

    fn check_lockout(&self) -> Option<u64> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(until) = g.locked_until {
            if until > now {
                return Some(until.duration_since(now).as_secs().max(1));
            }
            g.locked_until = None;
        }
        None
    }

    fn record_pin_failure(&self) -> Option<u64> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.pin_failures = g.pin_failures.saturating_add(1);
        let backoff_secs = match g.pin_failures {
            0..=4 => 0,
            5..=7 => 30,
            8..=11 => 120,
            _ => 300,
        };
        if backoff_secs > 0 {
            g.locked_until = Some(Instant::now() + Duration::from_secs(backoff_secs));
            Some(backoff_secs)
        } else {
            None
        }
    }

    fn record_pin_success(&self) -> String {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.pin_failures = 0;
        g.locked_until = None;
        let now = Instant::now();
        g.sessions.retain(|_, exp| *exp > now);
        if g.sessions.len() >= 128 {
            g.sessions.clear();
        }
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        g.sessions.insert(token.clone(), now + PARENT_SESSION_TTL);
        token
    }

    fn is_valid_session(&self, token: &str) -> bool {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(&exp) = g.sessions.get(token) {
            if exp > now {
                return true;
            }
            g.sessions.remove(token);
        }
        false
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    pub scanner: Arc<MediaScanner>,
    pub watcher: Option<Arc<LibraryWatcher>>,
    pub pairing: PairingInfo,
    pub hw_caps: HardwareCapabilities,
    pub cache: MediaCacheManager,
    pub transcoder: TranscodeManager,
    pub artwork_jobs: ArtworkJobManager,
    pub parent_auth: ParentAuthState,
    pub subtitle_sem: Arc<Semaphore>,
    pub analysis_sem: Arc<Semaphore>,
    pub music_tag_running: Arc<AtomicBool>,
    pub metrics: ServerMetrics,
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: msg.into(),
        }
    }

    fn not_found(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: msg.into(),
        }
    }

    fn forbidden(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            message: msg.into(),
        }
    }

    fn too_many_requests(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            message: msg.into(),
        }
    }

    fn internal(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: msg.into(),
        }
    }
}

fn extract_parent_token(headers: &HeaderMap) -> Option<String> {
    if let Some(tok) = headers
        .get("x-lhmc-parent-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(tok.to_string());
    }
    if let Some(cookie_hdr) = headers.get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        for part in cookie_hdr.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                if k.trim() == PARENT_SESSION_COOKIE && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

/// Server-side Parent/Admin authorization guard:
/// - When no Kids profile + PIN are active (`pin_required_for_adults == false`), passes freely (zero friction).
/// - Once a Kids profile + Parent PIN are active, requires a valid verified Parent session token/cookie!
fn require_parent_if_locked(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let pin_st = state.db.get_parental_pin_state()?;
    if !pin_st.pin_required_for_adults {
        return Ok(());
    }
    if let Some(tok) = extract_parent_token(headers) {
        if state.parent_auth.is_valid_session(&tok) {
            return Ok(());
        }
    }
    Err(ApiError::forbidden(
        "Eltern-PIN-Freigabe erforderlich (bitte erst über Eltern-PIN entsperren)",
    ))
}

fn is_allowed_lan_origin(origin: &HeaderValue) -> bool {
    let Ok(raw) = origin.to_str() else {
        return false;
    };
    if raw == "capacitor://localhost" || raw == "ionic://localhost" || raw == "app://localhost" {
        return true;
    }
    let Some(rest) = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".lan")
        || host_lower.ends_with(".home")
    {
        return true;
    }
    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

fn extract_profile_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-lhmc-profile")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn resolve_profile(
    state: &AppState,
    headers: &HeaderMap,
    query_profile: Option<&str>,
) -> Result<String, ApiError> {
    let from_hdr = extract_profile_header(headers);
    let requested = from_hdr.as_deref().or(query_profile);
    Ok(state.db.resolve_profile_id(requested)?)
}

impl From<DbError> for ApiError {
    fn from(err: DbError) -> Self {
        match err {
            DbError::Validation(m) => Self::bad_request(m),
            DbError::NotFound(m) => Self::not_found(m),
            other => Self::internal(other.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = serde_json::json!({
            "error": self.message,
        });
        (self.status, Json(body)).into_response()
    }
}

pub fn build_router(state: AppState) -> Router {
    // Strictly scoped LAN/loopback CORS (blocks cross-origin drive-by attacks from external websites!)
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin, _req| {
            is_allowed_lan_origin(origin)
        }))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::RANGE,
            header::IF_NONE_MATCH,
            HeaderName::from_static("x-lhmc-profile"),
            HeaderName::from_static("x-lhmc-parent-token"),
        ])
        .allow_credentials(true);

    Router::new()
        // Core & Discovery
        .route("/api/v1/health", get(health))
        .route("/api/v1/server/info", get(server_info))
        .route("/api/v1/server/capabilities", get(server_capabilities))
        // Storage Sources & Multi-HDD Scanner
        .route("/api/v1/sources", get(list_sources).post(create_source))
        .route("/api/v1/sources/{id}", delete(delete_source))
        .route("/api/v1/sources/{id}/scan", post(scan_single_source))
        .route("/api/v1/scan", post(scan_all_sources))
        .route("/api/v1/scan/status", get(get_scan_status))
        .route("/api/v1/library/reparse", post(reparse_library))
        .route("/api/v1/stats", get(get_library_stats))
        // Household Profiles, Duo Linking, Kids Parental Controls & Watchlists
        .route("/api/v1/profiles", get(list_profiles).post(create_profile))
        .route(
            "/api/v1/profiles/{id}",
            get(get_profile_by_id)
                .put(update_profile)
                .delete(delete_profile),
        )
        .route(
            "/api/v1/profiles/{id}/parental-status",
            get(get_profile_parental_status),
        )
        .route(
            "/api/v1/profiles/{id}/watch-time",
            post(record_profile_watch_time),
        )
        .route(
            "/api/v1/profiles/{id}/bonus-time",
            post(grant_profile_bonus_time),
        )
        .route(
            "/api/v1/profiles/{id}/kids-rule/{media_id}",
            put(put_kids_item_rule),
        )
        .route(
            "/api/v1/profiles/{id}/kids-rules/bulk",
            post(post_kids_item_rules_bulk),
        )
        .route("/api/v1/parental/pin-state", get(get_parental_pin_state))
        .route("/api/v1/parental/pin", put(put_parental_pin))
        .route("/api/v1/parental/verify-pin", post(verify_parental_pin))
        .route("/api/v1/playlists", get(list_playlists).post(create_playlist))
        .route("/api/v1/playlists/{id}", delete(delete_playlist))
        .route("/api/v1/playlists/{id}/items", post(add_playlist_item))
        .route(
            "/api/v1/playlists/{id}/items/{media_id}",
            delete(remove_playlist_item),
        )
        .route(
            "/api/v1/watchlist/{media_id}/toggle",
            post(toggle_watchlist_item),
        )
        // Crunchyroll-Style Franchise Grouping & Book Series / Author Grouping
        .route("/api/v1/franchises", get(list_franchises))
        .route("/api/v1/franchises/{key}", get(get_franchise_detail))
        .route("/api/v1/books/grouped", get(list_grouped_books))
        .route("/api/v1/books/groups/{mode}/{key}", get(get_book_group_detail))
        // Integrated In-Browser EPUB Reader (Manifest/TOC, Sanitized Chapters, Embedded Images)
        .route("/api/v1/books/{file_id}/manifest", get(get_book_manifest))
        .route(
            "/api/v1/books/{file_id}/chapter/{index}",
            get(get_book_chapter),
        )
        .route(
            "/api/v1/books/{file_id}/asset/{*asset_path}",
            get(get_book_asset),
        )
        // Catalog, Shelves, Search, Ratings & Preferences
        .route("/api/v1/home", get(get_home))
        .route("/api/v1/genres", get(list_genres))
        .route("/api/v1/music/albums", get(list_music_albums))
        .route("/api/v1/music/index-tags", post(trigger_music_tag_index))
        .route("/api/v1/media", get(list_media))
        .route("/api/v1/media/{id}", get(get_media_detail))
        .route("/api/v1/media/{id}/artwork/{kind}", get(get_media_artwork))
        .route("/api/v1/media/{id}/metadata/fetch", post(fetch_single_metadata))
        .route("/api/v1/media/{id}/metadata/embed-cover", post(embed_item_cover))
        .route("/api/v1/metadata/fetch", post(fetch_batch_metadata))
        .route("/api/v1/metadata/status", get(get_metadata_status))
        .route("/api/v1/metadata/stop", post(stop_metadata_job))
        .route("/api/v1/media/{id}/rating", put(put_media_rating))
        .route("/api/v1/media/{id}/preferences", put(put_media_preferences))
        // Cross-Device Progress & Offline Sync
        .route("/api/v1/progress/{content_hash}", put(put_progress))
        .route(
            "/api/v1/continue-watching/{media_id}",
            delete(remove_from_continue_watching),
        )
        .route("/api/v1/sync/progress", post(sync_progress))
        // Universal Playback Engine (Direct Play Range + Remux/HW-Transcode HLS + Subs + Fonts + Previews)
        .route("/api/v1/playback/session", post(create_playback_session))
        .route("/api/v1/stream/{file_id}", get(stream_media_file))
        .route("/api/v1/hls/{session_id}/{file_name}", get(serve_hls_file))
        .route("/api/v1/hls/{session_id}", delete(stop_hls_session))
        .route("/api/v1/media-files/{file_id}/preview", get(get_file_preview))
        .route(
            "/api/v1/media-files/{file_id}/analysis",
            get(get_file_video_analysis),
        )
        .route(
            "/api/v1/media-files/{file_id}/segments",
            put(put_manual_segment),
        )
        .route(
            "/api/v1/media-files/{file_id}/subtitles/{stream_idx}",
            get(get_embedded_subtitle),
        )
        .route("/api/v1/media-files/{file_id}/fonts", get(list_mkv_fonts))
        .route(
            "/api/v1/media-files/{file_id}/fonts/{font_name}",
            get(get_mkv_font),
        )
        .route("/api/v1/subtitles/external/{sub_id}", get(get_external_subtitle))
        // Embedded OLED Web / Smart-TV PWA (100% local, zero external CDN!)
        .fallback(serve_embedded_web_ui)
        .layer(middleware::from_fn_with_state(state.clone(), track_http_metrics))
        .layer(CompressionLayer::new())
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn track_http_metrics(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let _active = state.metrics.enter_request();
    let method = req.method().as_str().to_string();
    let path = req.uri().path().to_string();
    let ua = req
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let ip = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip().to_string())
        .unwrap_or_else(|| "lokal".to_string());

    let response = next.run(req).await;
    let status = response.status().as_u16();
    state
        .metrics
        .record_request(&ip, &ua, &method, &path, status);
    if status >= 500 {
        error!(client = %ip, method = %method, path = %path, status, "HTTP 5xx server error");
    }
    response
}

// ============================================================================
// CORE, DISCOVERY & CAPABILITIES
// ============================================================================

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
    server_id: String,
    server_name: String,
}

async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        server_id: state.pairing.server_id.clone(),
        server_name: state.pairing.server_name.clone(),
    })
}

async fn server_info(State(state): State<AppState>) -> Json<PairingInfo> {
    Json(state.pairing.clone())
}

#[derive(Serialize)]
struct ServerCapabilitiesResponse {
    version: &'static str,
    hardware: HardwareCapabilities,
    supported_media_kinds: &'static [&'static str],
    raw_jpeg_dedup_enabled: bool,
    hdd_sequential_io_enabled: bool,
}

async fn server_capabilities(State(state): State<AppState>) -> Json<ServerCapabilitiesResponse> {
    Json(ServerCapabilitiesResponse {
        version: env!("CARGO_PKG_VERSION"),
        hardware: state.hw_caps.clone(),
        supported_media_kinds: &[
            "movie",
            "series",
            "anime",
            "music",
            "music_video",
            "book",
            "audiobook",
            "photo",
            "home_video",
            "audio",
        ],
        raw_jpeg_dedup_enabled: true,
        hdd_sequential_io_enabled: true,
    })
}

// ============================================================================
// STORAGE SOURCES & SCANNER
// ============================================================================

async fn list_sources(
    State(state): State<AppState>,
) -> Result<Json<Vec<lhmc_db::StorageSource>>, ApiError> {
    let sources = state.db.list_storage_sources()?;
    Ok(Json(sources))
}

#[derive(Deserialize)]
struct CreateSourceQuery {
    #[serde(default)]
    scan_now: bool,
}

#[derive(Serialize)]
struct CreateSourceResponse {
    source: lhmc_db::StorageSource,
    scan_report: Option<lhmc_scanner::SourceScanReport>,
}

async fn create_source(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CreateSourceQuery>,
    Json(payload): Json<CreateStorageSource>,
) -> Result<(StatusCode, Json<CreateSourceResponse>), ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let source = state.db.upsert_storage_source(&payload)?;

    if let Some(ref watcher) = state.watcher {
        watcher.sync_watches().await;
    }

    let scan_report = if q.scan_now {
        let sc = Arc::clone(&state.scanner);
        let sid = source.id.clone();
        let rep = tokio::task::spawn_blocking(move || sc.scan_source(&sid, "manual"))
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(|e| ApiError::internal(e.to_string()))?;
        Some(rep)
    } else {
        None
    };

    Ok((
        StatusCode::CREATED,
        Json(CreateSourceResponse {
            source,
            scan_report,
        }),
    ))
}

async fn delete_source(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let deleted = state.db.delete_storage_source(&id)?;
    if !deleted {
        return Err(ApiError::not_found(format!("storage source {id}")));
    }
    if let Some(ref watcher) = state.watcher {
        watcher.sync_watches().await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn scan_all_sources(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<lhmc_scanner::SourceScanReport>>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let sc = Arc::clone(&state.scanner);
    let reports = tokio::task::spawn_blocking(move || sc.scan_all_sources("manual"))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .map_err(|e| ApiError::internal(e.to_string()))?;
    if let Some(ref watcher) = state.watcher {
        watcher.sync_watches().await;
    }
    Ok(Json(reports))
}

async fn get_scan_status(
    State(state): State<AppState>,
) -> Json<Vec<lhmc_scanner::LiveSourceScanProgress>> {
    Json(state.scanner.active_scans())
}

async fn reparse_library(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<lhmc_db::ReparseReport>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let sc = Arc::clone(&state.scanner);
    let report = tokio::task::spawn_blocking(move || sc.reparse_video_library())
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(report))
}

async fn get_library_stats(
    State(state): State<AppState>,
) -> Result<Json<lhmc_db::LibraryStats>, ApiError> {
    let stats = state.db.get_library_stats()?;
    Ok(Json(stats))
}

async fn serve_embedded_web_ui(uri: Uri) -> Response {
    let raw_path = uri.path().trim_start_matches('/');
    if raw_path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, "API route not found").into_response();
    }

    let lookup = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    let (resolved_name, asset) = if let Some(a) = EmbeddedWebAssets::get(lookup) {
        (lookup, Some(a))
    } else {
        ("index.html", EmbeddedWebAssets::get("index.html"))
    };
    let Some(file) = asset else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Embedded Web UI missing (run `npm run build` inside apps/lhmc_web)",
        )
            .into_response();
    };

    let mime = web_asset_mime(resolved_name);
    let cache_ctrl = if resolved_name.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache_ctrl)
        .header("x-content-type-options", "nosniff")
        .header("referrer-policy", "no-referrer")
        .header("x-frame-options", "SAMEORIGIN")
        .body(Body::from(file.data.into_owned()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn web_asset_mime(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e).unwrap_or("html");
    match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "webmanifest" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

async fn scan_single_source(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<lhmc_scanner::SourceScanReport>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let sc = Arc::clone(&state.scanner);
    let report = tokio::task::spawn_blocking(move || sc.scan_source(&id, "manual"))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .map_err(|e| match e {
            lhmc_scanner::ScanError::Db(db_err) => ApiError::from(db_err),
            other => ApiError::internal(other.to_string()),
        })?;
    if let Some(ref watcher) = state.watcher {
        watcher.sync_watches().await;
    }
    Ok(Json(report))
}

// ============================================================================
// HOUSEHOLD PROFILES, KIDS PARENTAL CONTROLS, WATCHLISTS & FRANCHISES
// ============================================================================

#[derive(Deserialize, Default)]
struct ProfileQuery {
    #[serde(default)]
    profile_id: Option<String>,
}

async fn list_profiles(
    State(state): State<AppState>,
) -> Result<Json<Vec<ProfileRecord>>, ApiError> {
    Ok(Json(state.db.list_profiles()?))
}

async fn get_profile_by_id(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ProfileRecord>, ApiError> {
    Ok(Json(state.db.get_profile(&id)?))
}

async fn create_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<CreateProfileInput>,
) -> Result<Response, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let had_pin = state.db.get_parental_pin_state()?.pin_configured;
    let supplied_pin = payload.parental_pin.as_deref().is_some_and(|p| p.trim().len() >= 4);
    let created = state.db.create_profile(&payload)?;
    let mut resp = (StatusCode::CREATED, Json(created)).into_response();
    // If parent just configured the very first Kids profile + PIN, immediately grant them a valid parent session cookie!
    if !had_pin && supplied_pin {
        let token = state.parent_auth.record_pin_success();
        if let Ok(cookie_val) = HeaderValue::from_str(&format!(
            "{PARENT_SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=43200"
        )) {
            resp.headers_mut().append(header::SET_COOKIE, cookie_val);
        }
        if let Ok(hdr_val) = HeaderValue::from_str(&token) {
            resp.headers_mut()
                .insert(HeaderName::from_static("x-lhmc-parent-token"), hdr_val);
        }
    }
    Ok(resp)
}

async fn update_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(payload): Json<UpdateProfileInput>,
) -> Result<Json<ProfileRecord>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let updated = state.db.update_profile(&id, &payload)?;
    Ok(Json(updated))
}

async fn delete_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let deleted = state.db.delete_profile(&id)?;
    if !deleted {
        return Err(ApiError::not_found(format!("profile {id}")));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn get_parental_pin_state(
    State(state): State<AppState>,
) -> Result<Json<ParentalPinState>, ApiError> {
    Ok(Json(state.db.get_parental_pin_state()?))
}

#[derive(Deserialize)]
struct SetParentalPinBody {
    pin: String,
    #[serde(default)]
    current_pin: Option<String>,
}

async fn put_parental_pin(
    State(state): State<AppState>,
    Json(body): Json<SetParentalPinBody>,
) -> Result<Response, ApiError> {
    if let Some(secs) = state.parent_auth.check_lockout() {
        return Err(ApiError::too_many_requests(format!(
            "Zu viele Fehlversuche – bitte {secs} Sekunden warten"
        )));
    }
    let st = state.db.get_parental_pin_state()?;
    if st.pin_configured {
        let cur = body.current_pin.as_deref().unwrap_or("");
        if !state.db.verify_parental_pin(cur)? {
            let _ = state.parent_auth.record_pin_failure();
            return Err(ApiError::forbidden("Aktuelle Eltern-PIN ist falsch"));
        }
    }
    let updated = state.db.set_parental_pin(&body.pin)?;
    let token = state.parent_auth.record_pin_success();
    let mut resp = Json(updated).into_response();
    if let Ok(cookie_val) = HeaderValue::from_str(&format!(
        "{PARENT_SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=43200"
    )) {
        resp.headers_mut().append(header::SET_COOKIE, cookie_val);
    }
    if let Ok(hdr_val) = HeaderValue::from_str(&token) {
        resp.headers_mut()
            .insert(HeaderName::from_static("x-lhmc-parent-token"), hdr_val);
    }
    Ok(resp)
}

#[derive(Deserialize)]
struct VerifyPinBody {
    pin: String,
}

#[derive(Serialize)]
struct VerifyPinResponse {
    valid: bool,
    state: ParentalPinState,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_token: Option<String>,
}

async fn verify_parental_pin(
    State(state): State<AppState>,
    Json(body): Json<VerifyPinBody>,
) -> Result<Response, ApiError> {
    if let Some(secs) = state.parent_auth.check_lockout() {
        return Err(ApiError::too_many_requests(format!(
            "Zu viele Fehlversuche – bitte {secs} Sekunden warten"
        )));
    }
    let valid = state.db.verify_parental_pin(&body.pin)?;
    let st = state.db.get_parental_pin_state()?;
    if !valid {
        if let Some(secs) = state.parent_auth.record_pin_failure() {
            return Err(ApiError::too_many_requests(format!(
                "Falsche PIN – kurz gesperrt ({secs}s)"
            )));
        }
        return Ok(Json(VerifyPinResponse {
            valid: false,
            state: st,
            parent_token: None,
        })
        .into_response());
    }

    let token = state.parent_auth.record_pin_success();
    let mut resp = Json(VerifyPinResponse {
        valid: true,
        state: st,
        parent_token: Some(token.clone()),
    })
    .into_response();
    if let Ok(cookie_val) = HeaderValue::from_str(&format!(
        "{PARENT_SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age=43200"
    )) {
        resp.headers_mut().append(header::SET_COOKIE, cookie_val);
    }
    Ok(resp)
}

async fn get_profile_parental_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<KidsParentalStatus>, ApiError> {
    Ok(Json(state.db.get_kids_parental_status(&id)?))
}

#[derive(Deserialize)]
struct RecordWatchTimeBody {
    delta_seconds: i64,
}

async fn record_profile_watch_time(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RecordWatchTimeBody>,
) -> Result<Json<KidsParentalStatus>, ApiError> {
    Ok(Json(state.db.record_kids_watch_seconds(&id, body.delta_seconds)?))
}

#[derive(Deserialize)]
struct GrantBonusTimeBody {
    bonus_minutes: i64,
    #[serde(default)]
    pin: Option<String>,
}

async fn grant_profile_bonus_time(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<GrantBonusTimeBody>,
) -> Result<Json<KidsParentalStatus>, ApiError> {
    if let Some(secs) = state.parent_auth.check_lockout() {
        return Err(ApiError::too_many_requests(format!(
            "Zu viele Fehlversuche – bitte {secs} Sekunden warten"
        )));
    }
    let pin_st = state.db.get_parental_pin_state()?;
    if pin_st.pin_configured {
        let has_session = extract_parent_token(&headers)
            .map(|t| state.parent_auth.is_valid_session(&t))
            .unwrap_or(false);
        if !has_session {
            let provided = body.pin.as_deref().unwrap_or("");
            if !state.db.verify_parental_pin(provided)? {
                let _ = state.parent_auth.record_pin_failure();
                return Err(ApiError::forbidden("Eltern-PIN ist falsch"));
            }
            let _ = state.parent_auth.record_pin_success();
        }
    }
    Ok(Json(state.db.grant_kids_bonus_minutes(&id, body.bonus_minutes)?))
}

#[derive(Deserialize)]
struct KidsRuleBody {
    #[serde(default)]
    rule: Option<String>,
}

async fn put_kids_item_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, media_id)): Path<(String, String)>,
    Json(body): Json<KidsRuleBody>,
) -> Result<StatusCode, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    state
        .db
        .set_kids_item_rule(&id, &media_id, body.rule.as_deref())?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct KidsBulkRuleBody {
    media_item_ids: Vec<String>,
    #[serde(default)]
    rule: Option<String>,
}

#[derive(Serialize)]
struct BulkRuleResponse {
    updated: usize,
}

async fn post_kids_item_rules_bulk(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<KidsBulkRuleBody>,
) -> Result<Json<BulkRuleResponse>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let updated =
        state
            .db
            .set_kids_items_rule_bulk(&id, &body.media_item_ids, body.rule.as_deref())?;
    Ok(Json(BulkRuleResponse { updated }))
}

async fn list_playlists(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<ProfilePlaylistsResponse>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    Ok(Json(state.db.list_playlists_for_profile(&pid)?))
}

#[derive(Deserialize)]
struct CreatePlaylistBody {
    name: String,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn create_playlist(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreatePlaylistBody>,
) -> Result<(StatusCode, Json<PlaylistSummary>), ApiError> {
    let pid = resolve_profile(&state, &headers, body.profile_id.as_deref())?;
    let pl = state.db.create_playlist(&pid, &body.name)?;
    Ok((StatusCode::CREATED, Json(pl)))
}

async fn delete_playlist(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let deleted = state.db.delete_playlist(&id)?;
    if !deleted {
        return Err(ApiError::not_found(format!("playlist {id}")));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct AddPlaylistItemBody {
    media_item_id: String,
    #[serde(default)]
    note: Option<String>,
}

async fn add_playlist_item(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AddPlaylistItemBody>,
) -> Result<StatusCode, ApiError> {
    state
        .db
        .add_playlist_item(&id, &body.media_item_id, body.note.as_deref())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_playlist_item(
    State(state): State<AppState>,
    Path((id, media_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    state.db.remove_playlist_item(&id, &media_id)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
struct ToggleWatchlistBody {
    #[serde(default)]
    profile_id: Option<String>,
}

#[derive(Serialize)]
struct ToggleWatchlistResponse {
    profile_id: String,
    media_item_id: String,
    in_watchlist: bool,
}

async fn toggle_watchlist_item(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(media_id): Path<String>,
    body: Option<Json<ToggleWatchlistBody>>,
) -> Result<Json<ToggleWatchlistResponse>, ApiError> {
    let target_pid = body.and_then(|b| b.0.profile_id);
    let pid = if let Some(ref explicit) = target_pid {
        state.db.resolve_profile_id(Some(explicit))?
    } else {
        resolve_profile(&state, &headers, None)?
    };
    let in_watchlist = state.db.toggle_watchlist_item(&pid, &media_id)?;
    Ok(Json(ToggleWatchlistResponse {
        profile_id: pid,
        media_item_id: media_id,
        in_watchlist,
    }))
}

#[derive(Deserialize, Default)]
struct FranchiseQuery {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn list_franchises(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FranchiseQuery>,
) -> Result<Json<Vec<lhmc_db::FranchiseSummary>>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let list = state
        .db
        .list_franchises_for_profile(&pid, q.kind.as_deref())?;
    Ok(Json(list))
}

async fn get_franchise_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<lhmc_db::FranchiseDetail>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let detail = state.db.get_franchise_detail_for_profile(&pid, &key)?;
    Ok(Json(detail))
}

#[derive(Deserialize, Default)]
struct GroupedBooksQuery {
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    min_rating: Option<f64>,
    #[serde(default)]
    favorite_only: Option<bool>,
    #[serde(default)]
    include_offline: Option<bool>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn list_grouped_books(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GroupedBooksQuery>,
) -> Result<Json<lhmc_db::GroupedBookCatalogResponse>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let res = state.db.list_grouped_books_for_profile(
        &pid,
        q.mode.as_deref().unwrap_or("series"),
        q.q.as_deref(),
        q.sort.as_deref(),
        q.min_rating,
        q.favorite_only.unwrap_or(false),
        q.include_offline.unwrap_or(true),
        q.limit.unwrap_or(50_000),
        q.offset.unwrap_or(0),
    )?;
    Ok(Json(res))
}

#[derive(Deserialize, Default)]
struct BookGroupDetailQuery {
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn get_book_group_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((mode, key)): Path<(String, String)>,
    Query(q): Query<BookGroupDetailQuery>,
) -> Result<Json<lhmc_db::BookGroupDetail>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let detail = state.db.get_book_group_detail_for_profile(
        &pid,
        &mode,
        &key,
        q.q.as_deref(),
        q.limit.unwrap_or(10_000),
        q.offset.unwrap_or(0),
    )?;
    Ok(Json(detail))
}

// ============================================================================
// CATALOG, ARTWORK, RATINGS & PREFERENCES
// ============================================================================

async fn get_home(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<lhmc_db::HomeShelves>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let shelves = state.db.get_home_shelves_for_profile(&pid)?;
    Ok(Json(shelves))
}

async fn list_media(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(filter): Query<MediaQueryFilter>,
) -> Result<Json<Vec<lhmc_db::MediaItemSummary>>, ApiError> {
    let pid = resolve_profile(&state, &headers, None)?;
    let items = state.db.query_media_for_profile(&pid, &filter)?;
    Ok(Json(items))
}

#[derive(Deserialize, Default)]
struct GenresQuery {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn list_genres(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GenresQuery>,
) -> Result<Json<Vec<GenreCount>>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let genres = state.db.list_genres_for_profile(&pid, q.kind.as_deref())?;
    Ok(Json(genres))
}

#[derive(Deserialize, Default)]
struct MusicAlbumsQuery {
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    genre: Option<String>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn list_music_albums(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MusicAlbumsQuery>,
) -> Result<Json<Vec<MusicAlbumSummary>>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let db = state.db.clone();
    let query_s = q.q.clone();
    let genre_s = q.genre.clone();
    let sort_s = q.sort.clone();
    let albums = tokio::task::spawn_blocking(move || {
        db.list_music_albums_for_profile(
            &pid,
            query_s.as_deref(),
            genre_s.as_deref(),
            sort_s.as_deref(),
        )
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))??;
    Ok(Json(albums))
}

#[derive(Serialize)]
struct MusicTagIndexResponse {
    started: bool,
    running: bool,
    remaining_artists: usize,
}

pub fn enrich_music_item_tags_blocking(db: &Database, media_item_id: &str) -> bool {
    let Ok(detail) = db.get_media_detail(media_item_id) else {
        return false;
    };
    if detail.item.kind != "music" && detail.item.kind != "audiobook" {
        return false;
    }
    let untagged: Vec<_> = detail
        .files
        .iter()
        .filter(|f| {
            f.availability == "online"
                && (f.extra_meta_json.trim().is_empty() || f.extra_meta_json.trim() == "{}")
        })
        .collect();
    if untagged.is_empty() {
        return false;
    }

    let mut updates: Vec<(String, Option<i64>, Option<i64>, String)> = Vec::with_capacity(untagged.len());
    let mut item_genres: Vec<String> = Vec::new();
    let mut best_year: Option<i64> = detail.item.release_year;

    for f in untagged {
        let p = PathBuf::from(&f.absolute_path);
        let tag = audio_tag::read_audio_tags(&p, false);
        let mut obj = serde_json::Map::new();
        obj.insert("tags_parsed".into(), serde_json::Value::Bool(true));

        let mut track_n: Option<i64> = f.track_number;
        let mut disc_n: Option<i64> = f.disc_number;

        if let Some(info) = tag {
            if let Some(ref album) = info.album {
                obj.insert("album".into(), serde_json::Value::String(album.clone()));
            }
            if let Some(ref genre) = info.genre {
                obj.insert("genre".into(), serde_json::Value::String(genre.clone()));
                item_genres.push(genre.clone());
            }
            if let Some(ref title) = info.title {
                obj.insert("title".into(), serde_json::Value::String(title.clone()));
            }
            if let Some(ref artist) = info.artist {
                obj.insert("artist".into(), serde_json::Value::String(artist.clone()));
            }
            if let Some(y) = info.year {
                obj.insert("year".into(), serde_json::Value::Number((y as i64).into()));
                if best_year.is_none() {
                    best_year = Some(y as i64);
                }
            }
            if info.has_cover {
                obj.insert("has_cover".into(), serde_json::Value::Bool(true));
            }
            if let Some(tn) = info.track_number {
                track_n = Some(tn as i64);
            }
            if let Some(dn) = info.disc_number {
                disc_n = Some(dn as i64);
            }
        }
        let json_str = serde_json::Value::Object(obj).to_string();
        updates.push((f.id.clone(), track_n, disc_n, json_str));
    }

    let _ = db.update_music_files_tags_batch(media_item_id, &updates, &item_genres, best_year);
    true
}

pub fn spawn_background_music_tag_indexer(db: Database, running_flag: Arc<AtomicBool>) -> bool {
    if running_flag.swap(true, Ordering::AcqRel) {
        return false;
    }
    tokio::spawn(async move {
        let db_bg = db.clone();
        let flag_bg = running_flag.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let mut total_artists = 0usize;
            loop {
                let batch = match db_bg.list_untagged_music_items(200) {
                    Ok(v) if !v.is_empty() => v,
                    _ => break,
                };
                for mid in batch {
                    if enrich_music_item_tags_blocking(&db_bg, &mid) {
                        total_artists += 1;
                    }
                }
            }
            if total_artists > 0 {
                info!(artists = total_artists, "Background music ID3/album/genre tag indexing finished");
            }
            flag_bg.store(false, Ordering::Release);
        })
        .await;
    });
    true
}

async fn trigger_music_tag_index(
    State(state): State<AppState>,
) -> Result<Json<MusicTagIndexResponse>, ApiError> {
    let remaining = state.db.list_untagged_music_items(10_000)?.len();
    let started = if remaining > 0 {
        spawn_background_music_tag_indexer(state.db.clone(), state.music_tag_running.clone())
    } else {
        false
    };
    Ok(Json(MusicTagIndexResponse {
        started,
        running: state.music_tag_running.load(Ordering::Acquire),
        remaining_artists: remaining,
    }))
}

async fn get_media_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<lhmc_db::MediaItemDetail>, ApiError> {
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    let mut detail = state.db.get_media_detail_for_profile(&pid, &id)?;
    // Lazy pure-Rust lofty tag enrichment when opening a music artist whose files aren't tagged in DB yet
    if (detail.item.kind == "music" || detail.item.kind == "audiobook")
        && detail.files.iter().any(|f| {
            f.availability == "online"
                && (f.extra_meta_json.trim().is_empty() || f.extra_meta_json.trim() == "{}")
        })
    {
        let db = state.db.clone();
        let mid = id.clone();
        let enriched = tokio::task::spawn_blocking(move || enrich_music_item_tags_blocking(&db, &mid))
            .await
            .unwrap_or(false);
        if enriched {
            detail = state.db.get_media_detail_for_profile(&pid, &id)?;
        }
    }
    Ok(Json(detail))
}

#[derive(Deserialize, Default)]
struct ArtworkQuery {
    #[serde(default)]
    w: Option<u32>,
    #[serde(default)]
    v: Option<String>,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn get_media_artwork(
    State(state): State<AppState>,
    Path((id, kind)): Path<(String, String)>,
    Query(q): Query<ArtworkQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    // Enforce server-side Kids content filter if a Kids profile is explicitly active
    if extract_profile_header(&headers).is_some() || q.profile_id.is_some() {
        let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
        if !state.db.is_media_allowed_for_profile(&pid, &id)? {
            return Err(ApiError::forbidden("Inhalt im Kinder-Modus gesperrt"));
        }
    }

    // Ultra-fast 0.1 ms PK lookup (replaces full get_media_detail — ~980× faster!)
    let info = state.db.get_media_artwork_info(&id)?;
    let kind_lower = kind.to_ascii_lowercase();
    let explicit_path = match kind_lower.as_str() {
        "poster" => info.poster_path.clone(),
        "backdrop" => info.backdrop_path.clone(),
        "logo" => info.logo_path.clone(),
        _ => return Err(ApiError::bad_request("artwork kind must be poster, backdrop, or logo")),
    };

    let cache_ctrl = if q.v.is_some() {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=86400"
    };

    if let Some(p) = explicit_path {
        let pb = PathBuf::from(&p);
        let cache = state.cache.clone();
        let cache_key = format!("art_{}_{}_{}", id, kind_lower, info.updated_at);
        let req_w = q.w;
        let is_logo = kind_lower == "logo";
        let resolved = tokio::task::spawn_blocking(move || {
            cache.resolve_artwork_file(&pb, &cache_key, req_w, is_logo)
        })
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;

        if let Ok(prev) = resolved {
            return Ok(stream_file_with_options(
                &prev.path,
                &headers,
                Some(prev.content_type),
                None,
                Some(cache_ctrl),
            )
            .await);
        }
    }

    // Fallback for poster/backdrop: resolve preview of the item's primary file (EPUB cover, RAW preview, audio art, video thumb!)
    if matches!(kind_lower.as_str(), "poster" | "backdrop") {
        if let Some(fid) = info.primary_file_id {
            let file = state.db.get_media_file(&fid)?;
            let cache = state.cache.clone();
            let req_w = q.w;
            let resolved =
                tokio::task::spawn_blocking(move || cache.resolve_file_preview(&file, req_w))
                    .await
                    .map_err(|e| ApiError::internal(e.to_string()))?;
            if let Ok(prev) = resolved {
                // Lazily persist extracted EPUB/audio embedded covers into DB so coverage stats stay accurate
                if kind_lower == "poster"
                    && info.poster_path.is_none()
                    && matches!(
                        prev.source,
                        "epub_cover" | "audio_lofty_cover" | "audio_embedded_cover"
                    )
                {
                    let p_str = prev.path.to_string_lossy().to_string();
                    let _ = state.db.update_media_item_artwork(&id, Some(&p_str), None, None);
                }
                return Ok(stream_file_with_options(
                    &prev.path,
                    &headers,
                    Some(prev.content_type),
                    None,
                    Some(cache_ctrl),
                )
                .await);
            }
        }
    }

    Err(ApiError::not_found(format!("artwork '{kind}' for media {id}")))
}

#[derive(Deserialize, Default)]
struct SingleFetchBody {
    #[serde(default)]
    custom_query: Option<String>,
    #[serde(default)]
    force_online: bool,
    #[serde(default)]
    embed_in_audio_tags: bool,
}

async fn fetch_single_metadata(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<SingleFetchBody>>,
) -> Result<Json<SingleFetchResult>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let opts = body.map(|b| b.0).unwrap_or_default();
    let db = state.db.clone();
    let cache_root = state.cache.cache_root().to_path_buf();
    let suppressor = state.watcher.as_ref().map(|w| w.suppressor());
    let mid = id.clone();

    let res = tokio::task::spawn_blocking(move || {
        fetch_single_item_blocking(
            &db,
            &cache_root,
            &mid,
            opts.custom_query,
            opts.force_online,
            opts.embed_in_audio_tags,
            suppressor.as_ref(),
        )
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?
    .map_err(ApiError::internal)?;

    Ok(Json(res))
}

#[derive(Deserialize, Default)]
struct EmbedCoverBody {
    #[serde(default)]
    force: bool,
}

async fn embed_item_cover(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<EmbedCoverBody>>,
) -> Result<Json<AudioEmbedSummary>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let force = body.map(|b| b.0.force).unwrap_or(false);
    let db = state.db.clone();
    let cache_root = state.cache.cache_root().to_path_buf();
    let suppressor = state.watcher.as_ref().map(|w| w.suppressor());

    let summary = tokio::task::spawn_blocking(move || {
        let fetcher = lhmc_metadata::fetcher::OnlineMetadataFetcher::new(&cache_root);
        let mut cache = std::collections::HashMap::new();
        embed_item_audio_covers(
            &db,
            &fetcher,
            &id,
            None,
            force,
            &mut cache,
            suppressor.as_ref(),
        )
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;

    Ok(Json(summary))
}

#[derive(Deserialize, Default)]
struct BatchFetchQuery {
    #[serde(default)]
    limit: Option<i64>,
    #[serde(default)]
    kinds: Option<String>,
    #[serde(default)]
    force_online: Option<bool>,
    #[serde(default)]
    embed_in_audio_tags: Option<bool>,
}

async fn fetch_batch_metadata(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BatchFetchQuery>,
    body: Option<Json<BatchArtworkRequest>>,
) -> Result<Json<ArtworkJobStatus>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    let req = if let Some(Json(b)) = body {
        b
    } else {
        let kinds = q
            .kinds
            .map(|s| {
                s.split(',')
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty())
                    .collect()
            })
            .unwrap_or_else(|| {
                vec![
                    "audiobook".into(),
                    "series".into(),
                    "anime".into(),
                    "movie".into(),
                    "music".into(),
                    "book".into(),
                ]
            });
        BatchArtworkRequest {
            kinds,
            limit: q.limit.unwrap_or(5000),
            force_online: q.force_online.unwrap_or(false),
            embed_in_audio_tags: q.embed_in_audio_tags.unwrap_or(false),
        }
    };

    let status = state
        .artwork_jobs
        .start_batch(state.db.clone(), state.cache.cache_root().to_path_buf(), req)
        .map_err(ApiError::internal)?;
    Ok(Json(status))
}

#[derive(Serialize)]
struct MetadataStatusResponse {
    job: ArtworkJobStatus,
    coverage: Vec<lhmc_db::ArtworkKindCoverage>,
}

async fn get_metadata_status(
    State(state): State<AppState>,
) -> Result<Json<MetadataStatusResponse>, ApiError> {
    let coverage = state.db.get_artwork_coverage()?;
    Ok(Json(MetadataStatusResponse {
        job: state.artwork_jobs.status(),
        coverage,
    }))
}

async fn stop_metadata_job(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ArtworkJobStatus>, ApiError> {
    require_parent_if_locked(&state, &headers)?;
    Ok(Json(state.artwork_jobs.request_stop()))
}

async fn put_media_rating(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(payload): Json<UserRatingUpsert>,
) -> Result<Json<lhmc_db::UserRating>, ApiError> {
    let pid = resolve_profile(&state, &headers, None)?;
    let rating = state.db.upsert_user_rating_for_profile(&pid, &id, &payload)?;
    Ok(Json(rating))
}

async fn put_media_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(payload): Json<TrackPreferencesUpsert>,
) -> Result<Json<lhmc_db::TrackPreferences>, ApiError> {
    let pid = resolve_profile(&state, &headers, None)?;
    let prefs = state
        .db
        .upsert_track_preferences_for_profile(&pid, &id, &payload)?;
    Ok(Json(prefs))
}

// ============================================================================
// CROSS-DEVICE PROGRESS & OFFLINE SYNC
// ============================================================================

#[derive(Deserialize)]
struct SingleProgressBody {
    #[serde(default)]
    position_ms: i64,
    #[serde(default)]
    duration_ms: i64,
    #[serde(default)]
    locator: Option<String>,
    #[serde(default)]
    progress_percent: Option<f64>,
    #[serde(default)]
    completed: Option<bool>,
    #[serde(default)]
    manual_override: bool,
    last_audio_stream_idx: Option<i64>,
    last_sub_stream_idx: Option<i64>,
    last_external_sub_id: Option<String>,
    device_id: Option<String>,
    client_updated_at_ms: Option<i64>,
    /// Optional watched delta in seconds since last heartbeat (tracks Kids Watchtimer!).
    #[serde(default)]
    watched_delta_secs: Option<i64>,
}

async fn put_progress(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(content_hash): Path<String>,
    Json(body): Json<SingleProgressBody>,
) -> Result<Json<lhmc_db::WatchProgressRecord>, ApiError> {
    let pid = resolve_profile(&state, &headers, None)?;
    if let Some(delta) = body.watched_delta_secs {
        if delta > 0 {
            let _ = state.db.record_kids_watch_seconds(&pid, delta);
        }
    }
    let rec = state.db.upsert_watch_progress_for_profile(
        &pid,
        &WatchProgressUpsert {
            content_hash,
            position_ms: body.position_ms,
            duration_ms: body.duration_ms,
            locator: body.locator,
            progress_percent: body.progress_percent,
            completed: body.completed,
            manual_override: body.manual_override,
            last_audio_stream_idx: body.last_audio_stream_idx,
            last_sub_stream_idx: body.last_sub_stream_idx,
            last_external_sub_id: body.last_external_sub_id,
            device_id: body.device_id,
            client_updated_at_ms: body.client_updated_at_ms,
        },
    )?;
    Ok(Json(rec))
}

async fn remove_from_continue_watching(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(media_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pid = resolve_profile(&state, &headers, None)?;
    state
        .db
        .clear_continue_watching_for_profile(&pid, &media_id)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct BatchSyncRequest {
    #[serde(default)]
    updates: Vec<WatchProgressUpsert>,
    #[serde(default)]
    since_version: Option<i64>,
}

async fn sync_progress(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<BatchSyncRequest>,
) -> Result<Json<lhmc_db::ProgressSyncResult>, ApiError> {
    let pid = resolve_profile(&state, &headers, None)?;
    let res = state
        .db
        .sync_watch_progress_batch_for_profile(&pid, &req.updates, req.since_version)?;
    Ok(Json(res))
}

// ============================================================================
// UNIVERSAL PLAYBACK ENGINE (DIRECT PLAY, REMUX/TRANSCODE HLS, SUBS, PREVIEWS)
// ============================================================================

#[derive(Deserialize)]
struct PlaybackSessionRequest {
    media_file_id: String,
    #[serde(default)]
    capabilities: Option<ClientCapabilities>,
    /// Convenience shortcut: `"native_mpv"`, `"web_chrome"`, `"web_safari"`, `"smart_tv"`
    #[serde(default)]
    client_preset: Option<String>,
    #[serde(default)]
    audio_stream_index: Option<i64>,
    #[serde(default)]
    subtitle_stream_index: Option<i64>,
    #[serde(default)]
    external_subtitle_id: Option<String>,
    #[serde(default)]
    start_position_ms: Option<i64>,
}

#[derive(Serialize)]
struct PlaybackSessionResponse {
    media_file_id: String,
    content_hash: String,
    stream_url: String,
    hls_session_id: Option<String>,
    decision: PlaybackDecision,
    duration_ms: Option<i64>,
    resume_position_ms: i64,
    resume_locator: Option<String>,
    subtitle_url: Option<String>,
    font_urls: Vec<String>,
    preview_url: String,
}

async fn create_playback_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PlaybackSessionRequest>,
) -> Result<Response, ApiError> {
    let pid = resolve_profile(&state, &headers, None)?;

    // Enforce Kids Mode Watchtimer & Bedtime BEFORE spinning up FFmpeg or opening file streams!
    let parental_status = state.db.get_kids_parental_status(&pid)?;
    if !parental_status.playback_allowed {
        let msg = parental_status
            .block_reason
            .clone()
            .unwrap_or_else(|| "Wiedergabe durch Kindersicherung gesperrt".into());
        let body = serde_json::json!({
            "error": msg,
            "parental_blocked": true,
            "parental_status": parental_status,
        });
        return Ok((StatusCode::FORBIDDEN, Json(body)).into_response());
    }

    let mut file = state.db.get_media_file(&req.media_file_id)?;

    // Server-side Kids Mode content gate (cannot be bypassed by guessing a media_file_id!)
    if !state.db.is_media_allowed_for_profile(&pid, &file.media_item_id)? {
        return Err(ApiError::forbidden(
            "Dieser Inhalt ist im Kinder-Modus nicht freigegeben",
        ));
    }

    let path = PathBuf::from(&file.absolute_path);
    if !path.exists() {
        return Err(ApiError::not_found(format!(
            "media file '{}' is currently offline/unreachable",
            file.file_name
        )));
    }

    // Lazy on-demand ffprobe for video/audio (keeps HDD bulk scans blazingly fast!)
    if file.ffprobe_probed_at.is_none()
        && (lhmc_parser::is_video_file(&path) || lhmc_parser::is_audio_file(&path))
    {
        let probe_path = path.clone();
        if let Ok(Some(probed)) =
            tokio::task::spawn_blocking(move || ffprobe_runner::probe_file(&probe_path)).await
        {
            let _ = state.db.update_file_probe_metadata(
                &file.id,
                probed.container_format.as_deref(),
                probed.duration_ms,
                probed.bitrate_bps,
                probed.width,
                probed.height,
                probed.video_codec.as_deref(),
                probed.video_profile.as_deref(),
                probed.video_bit_depth,
                probed.hdr_format.as_deref(),
                &probed.streams_json,
                &probed.chapters_json,
            );
            file = state.db.get_media_file(&file.id)?;
        }
    }

    let preset_name = req.client_preset.as_deref().unwrap_or("web_chrome");
    let caps = if let Some(c) = req.capabilities {
        c.fill_defaults_from_preset()
    } else if let Some(ref preset) = req.client_preset {
        ClientCapabilities::from_preset(preset)
    } else {
        ClientCapabilities::from_preset("web_chrome")
    };

    let prefs = state
        .db
        .get_track_preferences_for_profile(&pid, &file.media_item_id)?;
    let progress = state
        .db
        .get_progress_by_hash_for_profile(&pid, &file.content_hash)?;

    let decision = negotiate_playback(
        &file,
        &caps,
        &state.hw_caps,
        prefs.as_ref(),
        req.audio_stream_index,
        req.subtitle_stream_index,
        req.external_subtitle_id.as_deref(),
    );

    info!(
        profile = %pid,
        file = %file.file_name,
        preset = %preset_name,
        mode = ?decision.mode,
        reason = %decision.reason,
        "Playback session negotiated"
    );

    let resume_position_ms = req
        .start_position_ms
        .or_else(|| progress.as_ref().filter(|p| !p.completed).map(|p| p.position_ms))
        .unwrap_or(0);
    let resume_locator = progress.as_ref().and_then(|p| p.locator.clone());

    let (stream_url, hls_session_id) = match decision.mode {
        PlaybackMode::DirectPlay => (format!("/api/v1/stream/{}", file.id), None),
        PlaybackMode::DirectStreamRemux | PlaybackMode::HardwareTranscode => {
            let start_secs = (resume_position_ms as f64) / 1000.0;
            let sid = state
                .transcoder
                .start_hls_session(&path, &decision, start_secs, caps.max_bitrate_bps)
                .await
                .map_err(|e| ApiError::internal(e.to_string()))?;
            (format!("/api/v1/hls/{sid}/index.m3u8"), Some(sid))
        }
    };

    let subtitle_url = match decision.subtitle_delivery {
        SubtitleDeliveryMode::JassubWasm => {
            if let Some(ref ext) = decision.selected_external_subtitle {
                Some(format!("/api/v1/subtitles/external/{}?format=raw", ext.id))
            } else {
                decision
                    .selected_subtitle_index
                    .map(|idx| format!("/api/v1/media-files/{}/subtitles/{idx}?format=ass", file.id))
            }
        }
        SubtitleDeliveryMode::WebVtt => {
            if let Some(ref ext) = decision.selected_external_subtitle {
                Some(format!("/api/v1/subtitles/external/{}?format=vtt", ext.id))
            } else {
                decision
                    .selected_subtitle_index
                    .map(|idx| format!("/api/v1/media-files/{}/subtitles/{idx}?format=vtt", file.id))
            }
        }
        SubtitleDeliveryMode::Native => decision
            .selected_external_subtitle
            .as_ref()
            .map(|ext| format!("/api/v1/subtitles/external/{}?format=raw", ext.id)),
        SubtitleDeliveryMode::None | SubtitleDeliveryMode::BurnIn => None,
    };

    let font_urls = if decision.subtitle_delivery == SubtitleDeliveryMode::JassubWasm
        && !decision.font_attachments.is_empty()
    {
        decision
            .font_attachments
            .iter()
            .filter_map(|f| f.filename.as_ref())
            .map(|name| format!("/api/v1/media-files/{}/fonts/{name}", file.id))
            .collect()
    } else {
        Vec::new()
    };

    Ok(Json(PlaybackSessionResponse {
        media_file_id: file.id.clone(),
        content_hash: file.content_hash,
        stream_url,
        hls_session_id,
        decision,
        duration_ms: file.duration_ms,
        resume_position_ms,
        resume_locator,
        subtitle_url,
        font_urls,
        preview_url: format!("/api/v1/media-files/{}/preview", file.id),
    })
    .into_response())
}

async fn stream_media_file(
    State(state): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<ProfileQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file = state.db.get_media_file(&file_id)?;
    if extract_profile_header(&headers).is_some() || q.profile_id.is_some() {
        let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
        if !state.db.is_media_allowed_for_profile(&pid, &file.media_item_id)? {
            return Err(ApiError::forbidden(
                "Dieser Inhalt ist im Kinder-Modus nicht freigegeben",
            ));
        }
        let st = state.db.get_kids_parental_status(&pid)?;
        if !st.playback_allowed {
            return Err(ApiError::forbidden(
                st.block_reason
                    .unwrap_or_else(|| "Wiedergabe durch Kindersicherung gesperrt".into()),
            ));
        }
    }
    let path = PathBuf::from(&file.absolute_path);
    if !path.exists() {
        return Err(ApiError::not_found(format!(
            "media file '{}' is offline/unreachable",
            file.file_name
        )));
    }
    Ok(stream_file_with_range(&path, &headers, None, Some(&file.content_hash)).await)
}

async fn serve_hls_file(
    State(state): State<AppState>,
    Path((session_id, file_name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let path = state
        .transcoder
        .resolve_session_file(&session_id, &file_name)
        .await
        .map_err(|_| ApiError::not_found("hls segment or playlist not found"))?;
    let mime = mime_for_path(&path);
    let mut resp = stream_file_with_range(&path, &headers, Some(mime), None).await;
    if file_name.ends_with(".m3u8") {
        // Growing EVENT playlists MUST NEVER be cached by mobile Safari / Chrome!
        resp.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache, no-store, must-revalidate"),
        );
        resp.headers_mut()
            .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    } else {
        resp.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=3600"),
        );
    }
    Ok(resp)
}

async fn stop_hls_session(
    State(state): State<AppState>,
    Path(session_id): Path<String>,
) -> StatusCode {
    if state.transcoder.stop_session(&session_id).await {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

#[derive(Deserialize, Default)]
struct PreviewQuery {
    #[serde(default)]
    w: Option<u32>,
    #[serde(default)]
    profile_id: Option<String>,
}

async fn get_file_preview(
    State(state): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<PreviewQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file = state.db.get_media_file(&file_id)?;
    if extract_profile_header(&headers).is_some() || q.profile_id.is_some() {
        let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
        if !state.db.is_media_allowed_for_profile(&pid, &file.media_item_id)? {
            return Err(ApiError::forbidden("Inhalt im Kinder-Modus gesperrt"));
        }
    }
    let cache = state.cache.clone();
    let req_w = q.w;
    let resolved =
        tokio::task::spawn_blocking(move || cache.resolve_file_preview(&file, req_w))
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(|_| ApiError::not_found("preview unavailable for this media file"))?;

    let mut resp = stream_file_with_options(
        &resolved.path,
        &headers,
        Some(resolved.content_type),
        None,
        Some("public, max-age=604800, immutable"),
    )
    .await;
    if let Ok(val) = axum::http::HeaderValue::from_str(resolved.source) {
        resp.headers_mut().insert("x-lhmc-preview-source", val);
    }
    Ok(resp)
}

/// Asynchronous non-blocking video analysis endpoint: returns cached (or freshly computed)
/// letterbox black-bar crop rectangle (`cropdetect`) AND Intro/Recap/Outro/Credits skip segments
/// (from embedded chapters, cross-episode audio fingerprinting, or end-credits blackdetect).
async fn get_file_video_analysis(
    State(state): State<AppState>,
    Path(file_id): Path<String>,
    headers: HeaderMap,
    Query(q): Query<ProfileQuery>,
) -> Result<Json<VideoAnalysisRecord>, ApiError> {
    let mut file = state.db.get_media_file(&file_id)?;
    if extract_profile_header(&headers).is_some() || q.profile_id.is_some() {
        let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
        if !state.db.is_media_allowed_for_profile(&pid, &file.media_item_id)? {
            return Err(ApiError::forbidden("Inhalt im Kinder-Modus gesperrt"));
        }
    }

    let existing = state.db.get_video_analysis(&file_id)?;
    if existing.crop_detected_at.is_some() && existing.segments_analyzed_at.is_some() {
        return Ok(Json(existing));
    }

    let path = PathBuf::from(&file.absolute_path);
    if !path.exists() || !lhmc_parser::is_video_file(&path) {
        return Ok(Json(existing));
    }

    let _permit = state
        .analysis_sem
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;

    // Re-check cache after acquiring semaphore in case another request just completed it
    let existing = state.db.get_video_analysis(&file_id)?;
    if existing.crop_detected_at.is_some() && existing.segments_analyzed_at.is_some() {
        return Ok(Json(existing));
    }

    // Ensure ffprobe metadata (duration/width/height/chapters) exists first
    if file.ffprobe_probed_at.is_none() {
        let probe_path = path.clone();
        if let Ok(Some(probed)) =
            tokio::task::spawn_blocking(move || ffprobe_runner::probe_file(&probe_path)).await
        {
            let _ = state.db.update_file_probe_metadata(
                &file.id,
                probed.container_format.as_deref(),
                probed.duration_ms,
                probed.bitrate_bps,
                probed.width,
                probed.height,
                probed.video_codec.as_deref(),
                probed.video_profile.as_deref(),
                probed.video_bit_depth,
                probed.hdr_format.as_deref(),
                &probed.streams_json,
                &probed.chapters_json,
            );
            if let Ok(refreshed) = state.db.get_media_file(&file.id) {
                file = refreshed;
            }
        }
    }

    let need_crop = existing.crop_detected_at.is_none();
    let need_segments = existing.segments_analyzed_at.is_none();
    let siblings = if need_segments && file.episode_id.is_some() {
        state.db.list_season_sibling_files(&file_id).unwrap_or_default()
    } else {
        Vec::new()
    };

    let db = state.db.clone();
    let fid = file_id.clone();
    let chapters_json = file.chapters_json.clone();
    let duration_ms = file.duration_ms;
    let width = file.width;
    let height = file.height;

    // Fast path (~1.5s): detect burned-in black bars (cropdetect) + parse instant embedded chapters
    // so the player receives black-bar crop IMMEDIATELY without waiting on heavy segment analysis!
    let path_fast = path.clone();
    let db_fast = db.clone();
    let fid_fast = fid.clone();
    let chapters_fast = chapters_json.clone();
    let (fast_result, chapter_has_intro, chapter_has_outro) = tokio::task::spawn_blocking(move || {
        if need_crop {
            let crop = detect_video_crop(&path_fast, duration_ms, width, height);
            let _ = db_fast.save_video_crop_analysis(&fid_fast, crop.as_ref());
        }

        let mut has_intro = false;
        let mut has_outro = false;
        if need_segments {
            let segs = detect_segments_from_chapters(&chapters_fast, duration_ms);
            has_intro = segs.iter().any(|s| s.segment_type == "intro");
            has_outro = segs
                .iter()
                .any(|s| s.segment_type == "outro" || s.segment_type == "credits");
            if !segs.is_empty() && has_intro && has_outro {
                let _ = db_fast.replace_auto_media_segments(&fid_fast, &segs);
            } else if !segs.is_empty() {
                // Save chapters immediately; background pass will enrich missing intro/credits
                let _ = db_fast.replace_auto_media_segments(&fid_fast, &segs);
            }
        }
        (db_fast.get_video_analysis(&fid_fast), has_intro, has_outro)
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;

    let fast_record = fast_result?;

    // Background pass for audio-fingerprint intro/outro & keyframe end-credits detection
    if need_segments && !(chapter_has_intro && chapter_has_outro) {
        let sem_bg = state.analysis_sem.clone();
        tokio::spawn(async move {
            let Ok(_bg_permit) = sem_bg.acquire_owned().await else {
                return;
            };
            let _ = tokio::task::spawn_blocking(move || {
                let mut segs: Vec<MediaSegmentInput> =
                    detect_segments_from_chapters(&chapters_json, duration_ms);

                let has_intro = segs.iter().any(|s| s.segment_type == "intro");
                let has_outro_or_credits = segs
                    .iter()
                    .any(|s| s.segment_type == "outro" || s.segment_type == "credits");

                if (!has_intro || !has_outro_or_credits) && !siblings.is_empty() {
                    if let Some(target_dur) = duration_ms {
                        for sib in siblings.iter().take(2) {
                            let sib_path = PathBuf::from(&sib.absolute_path);
                            if !sib_path.exists() {
                                continue;
                            }
                            let sib_dur = sib.duration_ms.unwrap_or(target_dur);
                            let matched =
                                detect_intro_outro_by_audio(&path, target_dur, &sib_path, sib_dur);
                            if !matched.is_empty() {
                                for m in matched {
                                    if !segs.iter().any(|s| s.segment_type == m.segment_type) {
                                        segs.push(m);
                                    }
                                }
                                break;
                            }
                        }
                    }
                }

                let still_no_credits = !segs
                    .iter()
                    .any(|s| s.segment_type == "outro" || s.segment_type == "credits");
                if still_no_credits {
                    if let Some(dur) = duration_ms {
                        if let Some(cred) = detect_end_credits_blackdetect(&path, dur) {
                            segs.push(cred);
                        }
                    }
                }

                let _ = db.replace_auto_media_segments(&fid, &segs);
            })
            .await;
        });
    }

    Ok(Json(fast_record))
}

async fn put_manual_segment(
    State(state): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<MediaSegmentInput>,
) -> Result<Json<Vec<MediaSegment>>, ApiError> {
    let segs = state.db.upsert_manual_media_segment(&file_id, &body)?;
    Ok(Json(segs))
}

// ============================================================================
// INTEGRATED IN-BROWSER EPUB READER API (TOC / CHAPTERS / IMAGES)
// ============================================================================

async fn get_book_manifest(
    State(state): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<ProfileQuery>,
    headers: HeaderMap,
) -> Result<Json<epub::EpubReaderManifest>, ApiError> {
    let file = state.db.get_media_file(&file_id)?;
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    if !state.db.is_media_allowed_for_profile(&pid, &file.media_item_id)? {
        return Err(ApiError::forbidden(
            "Dieses Buch ist im Kinder-Modus nicht freigegeben",
        ));
    }
    if !file.extension.eq_ignore_ascii_case("epub") {
        return Err(ApiError::bad_request(
            "Integrierter Reader unterstützt derzeit das .epub-Format",
        ));
    }
    let path = PathBuf::from(&file.absolute_path);
    if !path.exists() {
        return Err(ApiError::not_found("E-Book-Datei ist aktuell offline"));
    }
    let manifest = tokio::task::spawn_blocking(move || epub::read_epub_manifest(&path))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::internal("EPUB-Inhaltsverzeichnis konnte nicht gelesen werden"))?;
    Ok(Json(manifest))
}

async fn get_book_chapter(
    State(state): State<AppState>,
    Path((file_id, index)): Path<(String, usize)>,
    Query(q): Query<ProfileQuery>,
    headers: HeaderMap,
) -> Result<Json<epub::EpubChapterContent>, ApiError> {
    let file = state.db.get_media_file(&file_id)?;
    let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
    if !state.db.is_media_allowed_for_profile(&pid, &file.media_item_id)? {
        return Err(ApiError::forbidden(
            "Dieses Buch ist im Kinder-Modus nicht freigegeben",
        ));
    }
    if !file.extension.eq_ignore_ascii_case("epub") {
        return Err(ApiError::bad_request(
            "Integrierter Reader unterstützt derzeit das .epub-Format",
        ));
    }
    let path = PathBuf::from(&file.absolute_path);
    if !path.exists() {
        return Err(ApiError::not_found("E-Book-Datei ist aktuell offline"));
    }
    let fid = file.id.clone();
    let chapter = tokio::task::spawn_blocking(move || epub::read_epub_chapter(&path, index, &fid))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("Kapitel {index} nicht gefunden")))?;
    Ok(Json(chapter))
}

async fn get_book_asset(
    State(state): State<AppState>,
    Path((file_id, asset_path)): Path<(String, String)>,
    Query(q): Query<ProfileQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let file = state.db.get_media_file(&file_id)?;
    if extract_profile_header(&headers).is_some() || q.profile_id.is_some() {
        let pid = resolve_profile(&state, &headers, q.profile_id.as_deref())?;
        if !state.db.is_media_allowed_for_profile(&pid, &file.media_item_id)? {
            return Err(ApiError::forbidden("Inhalt im Kinder-Modus gesperrt"));
        }
    }
    let path = PathBuf::from(&file.absolute_path);
    if !path.exists() {
        return Err(ApiError::not_found("E-Book-Datei ist aktuell offline"));
    }
    let (bytes, mime) = tokio::task::spawn_blocking(move || epub::read_epub_asset(&path, &asset_path))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("EPUB-Bild nicht gefunden"))?;

    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "public, max-age=604800, immutable")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()))
}

#[derive(Deserialize)]
struct SubtitleFormatQuery {
    #[serde(default = "default_raw")]
    format: String,
}

fn default_raw() -> String {
    "raw".into()
}

async fn get_embedded_subtitle(
    State(state): State<AppState>,
    Path((file_id, stream_idx)): Path<(String, i64)>,
    Query(q): Query<SubtitleFormatQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if !(0..=128).contains(&stream_idx) {
        return Err(ApiError::bad_request("invalid subtitle stream index"));
    }
    let file = state.db.get_media_file(&file_id)?;
    // Validate stream_idx actually refers to a subtitle stream if tracks have been probed!
    let tracks = parse_stream_tracks(&file.streams_json);
    if !tracks.is_empty()
        && !tracks
            .iter()
            .any(|t| t.index == stream_idx && t.codec_type.eq_ignore_ascii_case("subtitle"))
    {
        return Err(ApiError::bad_request(
            "requested stream index is not a subtitle track",
        ));
    }

    let video_path = PathBuf::from(&file.absolute_path);
    if !video_path.exists() {
        return Err(ApiError::not_found("media file offline"));
    }

    let _permit = state
        .subtitle_sem
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;

    let cache_root = state.cache.cache_root().to_path_buf();
    let hash = file.content_hash.clone();
    let target_fmt = if q.format == "raw" { "ass".into() } else { q.format };

    let extracted = tokio::task::spawn_blocking(move || {
        extract_embedded_subtitle(&cache_root, &hash, &video_path, stream_idx, &target_fmt)
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?
    .ok_or_else(|| ApiError::not_found("failed to extract embedded subtitle stream"))?;

    Ok(stream_file_with_options(
        &extracted.0,
        &headers,
        Some(extracted.1),
        None,
        Some("public, max-age=604800"),
    )
    .await)
}

async fn get_external_subtitle(
    State(state): State<AppState>,
    Path(sub_id): Path<String>,
    Query(q): Query<SubtitleFormatQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let sub = state.db.get_external_subtitle(&sub_id)?;
    let path = PathBuf::from(&sub.absolute_path);
    if !path.exists() {
        return Err(ApiError::not_found("external subtitle file offline"));
    }

    if q.format.eq_ignore_ascii_case("vtt") && sub.format.eq_ignore_ascii_case("srt") {
        let srt = tokio::fs::read_to_string(&path)
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let vtt = srt_to_webvtt(&srt);
        return Ok((
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/vtt; charset=utf-8")],
            vtt,
        )
            .into_response());
    }

    Ok(stream_file_with_range(&path, &headers, None, None).await)
}

async fn list_mkv_fonts(
    State(state): State<AppState>,
    Path(file_id): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    let file = state.db.get_media_file(&file_id)?;
    let video_path = PathBuf::from(&file.absolute_path);
    if !video_path.exists() {
        return Err(ApiError::not_found("media file offline"));
    }
    let cache_root = state.cache.cache_root().to_path_buf();
    let hash = file.content_hash.clone();
    let fonts = tokio::task::spawn_blocking(move || extract_mkv_fonts(&cache_root, &hash, &video_path))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;

    let urls: Vec<String> = fonts
        .into_iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
        .map(|name| format!("/api/v1/media-files/{file_id}/fonts/{name}"))
        .collect();
    Ok(Json(urls))
}

async fn get_mkv_font(
    State(state): State<AppState>,
    Path((file_id, font_name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if font_name.contains('/') || font_name.contains('\\') || font_name.contains("..") {
        return Err(ApiError::bad_request("invalid font name"));
    }
    let file = state.db.get_media_file(&file_id)?;
    let video_path = PathBuf::from(&file.absolute_path);
    let cache_root = state.cache.cache_root().to_path_buf();
    let hash = file.content_hash.clone();
    let fonts = tokio::task::spawn_blocking(move || extract_mkv_fonts(&cache_root, &hash, &video_path))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;

    let target = fonts
        .into_iter()
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case(&font_name))
                .unwrap_or(false)
        })
        .ok_or_else(|| ApiError::not_found("font attachment not found"))?;

    Ok(stream_file_with_range(&target, &headers, None, None).await)
}
