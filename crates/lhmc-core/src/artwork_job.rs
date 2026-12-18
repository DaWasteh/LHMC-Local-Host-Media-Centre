use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lhmc_db::Database;
use lhmc_hash::compute_quick_hash;
use lhmc_metadata::audio_tag::{self, EmbedOutcome};
use lhmc_metadata::fetcher::{CoverLookupRequest, OnlineMetadataFetcher};
use lhmc_scanner::watcher::WatcherSuppressor;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

#[derive(Debug, Clone, Deserialize)]
pub struct BatchArtworkRequest {
    #[serde(default = "default_kinds")]
    pub kinds: Vec<String>,
    #[serde(default = "default_limit")]
    pub limit: i64,
    #[serde(default)]
    pub force_online: bool,
    #[serde(default)]
    pub embed_in_audio_tags: bool,
}

fn default_kinds() -> Vec<String> {
    vec![
        "audiobook".into(),
        "series".into(),
        "anime".into(),
        "movie".into(),
        "music".into(),
        "book".into(),
    ]
}

fn default_limit() -> i64 {
    5000
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtworkJobStatus {
    pub running: bool,
    pub kinds: Vec<String>,
    pub embed_in_audio_tags: bool,
    pub total: usize,
    pub processed: usize,
    pub updated: usize,
    pub local_extracted: usize,
    pub online_fetched: usize,
    pub embedded_audio_files: usize,
    pub skipped_audio_files: usize,
    pub failed: usize,
    pub current_kind: Option<String>,
    pub current_title: Option<String>,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AudioEmbedSummary {
    pub embedded: usize,
    pub skipped: usize,
    pub unsupported: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SingleFetchResult {
    pub updated: bool,
    pub source: Option<String>,
    pub embed_summary: Option<AudioEmbedSummary>,
}

#[derive(Clone)]
pub struct ArtworkJobManager {
    status: Arc<Mutex<ArtworkJobStatus>>,
    cancel_flag: Arc<AtomicBool>,
    watcher_suppressor: Option<WatcherSuppressor>,
}

impl Default for ArtworkJobManager {
    fn default() -> Self {
        Self::new(None)
    }
}

impl ArtworkJobManager {
    pub fn new(watcher_suppressor: Option<WatcherSuppressor>) -> Self {
        Self {
            status: Arc::new(Mutex::new(ArtworkJobStatus::default())),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            watcher_suppressor,
        }
    }

    pub fn status(&self) -> ArtworkJobStatus {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn request_stop(&self) -> ArtworkJobStatus {
        self.cancel_flag.store(true, Ordering::SeqCst);
        self.status()
    }

    /// Launches a polite background Cover-Art & optional ID3v2.3/FLAC/MP4 tag-embedding job.
    pub fn start_batch(
        &self,
        db: Database,
        cache_root: PathBuf,
        req: BatchArtworkRequest,
    ) -> Result<ArtworkJobStatus, String> {
        {
            let guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
            if guard.running {
                return Ok(guard.clone());
            }
        }

        let allowed = ["movie", "series", "anime", "music", "book", "audiobook"];
        let kinds: Vec<String> = req
            .kinds
            .into_iter()
            .map(|k| k.to_ascii_lowercase())
            .filter(|k| allowed.contains(&k.as_str()))
            .collect();
        let kinds = if kinds.is_empty() {
            default_kinds()
        } else {
            kinds
        };
        let limit = req.limit.clamp(1, 50_000);

        let candidates = db
            .list_media_needing_posters(&kinds, limit, req.force_online)
            .map_err(|e| e.to_string())?;

        // Also include audio items that ALREADY have a poster when `embed_in_audio_tags` is requested
        // and no missing-poster items were found (handled naturally via `force_online = false` below
        // if user embeds explicitly per item or passes force_online).
        let total = candidates.len();
        self.cancel_flag.store(false, Ordering::SeqCst);

        let initial = ArtworkJobStatus {
            running: total > 0,
            kinds: kinds.clone(),
            embed_in_audio_tags: req.embed_in_audio_tags,
            total,
            processed: 0,
            updated: 0,
            local_extracted: 0,
            online_fetched: 0,
            embedded_audio_files: 0,
            skipped_audio_files: 0,
            failed: 0,
            current_kind: None,
            current_title: None,
            started_at_ms: Some(now_unix_ms()),
            finished_at_ms: if total == 0 { Some(now_unix_ms()) } else { None },
        };

        {
            let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
            *guard = initial.clone();
        }

        if total == 0 {
            return Ok(initial);
        }

        let status_arc = Arc::clone(&self.status);
        let cancel_arc = Arc::clone(&self.cancel_flag);
        let suppressor = self.watcher_suppressor.clone();
        let embed_audio = req.embed_in_audio_tags;
        let force_online = req.force_online;

        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                let fetcher = OnlineMetadataFetcher::new(&cache_root);
                let mut track_cover_cache: HashMap<String, Option<Vec<u8>>> = HashMap::new();

                for cand in candidates {
                    if cancel_arc.load(Ordering::SeqCst) {
                        info!("Cover-Art batch job stopped by user request");
                        break;
                    }

                    {
                        let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                        st.current_kind = Some(cand.kind.clone());
                        st.current_title = Some(cand.title.clone());
                    }

                    let lookup = CoverLookupRequest {
                        media_id: cand.id.clone(),
                        kind: cand.kind.clone(),
                        title: cand.title.clone(),
                        artist_or_author: cand.artist_or_author.clone(),
                        release_year: cand.release_year,
                        primary_file_path: cand.primary_file_path.as_deref().map(PathBuf::from),
                        episode_count: cand.episode_count,
                        custom_query: None,
                        force_online,
                    };

                    let used_network;
                    let mut saved_poster: Option<PathBuf> = None;

                    if let Some(meta) = fetcher.resolve_cover(&lookup) {
                        let is_local = matches!(
                            meta.source.as_str(),
                            "embedded_epub_cover" | "embedded_audio_tag" | "local_folder_art"
                        );
                        used_network = !is_local;
                        saved_poster = meta.poster_path.clone();

                        let p = meta.poster_path.as_ref().map(|x| x.to_string_lossy().to_string());
                        let b = meta.backdrop_path.as_ref().map(|x| x.to_string_lossy().to_string());
                        let l = meta.logo_path.as_ref().map(|x| x.to_string_lossy().to_string());

                        if db
                            .update_media_item_fetched_metadata(
                                &cand.id,
                                &meta.source,
                                p.as_deref(),
                                b.as_deref(),
                                l.as_deref(),
                                meta.overview.as_deref(),
                                meta.release_year,
                                &meta.genres,
                            )
                            .is_ok()
                        {
                            let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                            st.updated += 1;
                            if is_local {
                                st.local_extracted += 1;
                            } else {
                                st.online_fetched += 1;
                            }
                        } else {
                            let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                            st.failed += 1;
                        }
                    } else {
                        // A failed lookup likely queried online providers
                        used_network = cand.kind != "book";
                        let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                        st.failed += 1;
                    }

                    // Optional direct lossless ID3v2.3 / FLAC / MP4 cover embedding (like Mp3tag!)
                    if embed_audio && matches!(cand.kind.as_str(), "music" | "audiobook") {
                        let summary = embed_item_audio_covers(
                            &db,
                            &fetcher,
                            &cand.id,
                            saved_poster.as_deref(),
                            false,
                            &mut track_cover_cache,
                            suppressor.as_ref(),
                        );
                        let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                        st.embedded_audio_files += summary.embedded;
                        st.skipped_audio_files += summary.skipped;
                    }

                    {
                        let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                        st.processed += 1;
                    }

                    // Only pace network calls; local EPUB / folder art runs at full sequential speed!
                    if used_network {
                        std::thread::sleep(Duration::from_millis(160));
                    }
                }

                let mut st = status_arc.lock().unwrap_or_else(|e| e.into_inner());
                st.running = false;
                st.current_kind = None;
                st.current_title = None;
                st.finished_at_ms = Some(now_unix_ms());
                info!(
                    processed = st.processed,
                    updated = st.updated,
                    local_extracted = st.local_extracted,
                    online_fetched = st.online_fetched,
                    embedded_audio_files = st.embedded_audio_files,
                    failed = st.failed,
                    "Cover-Art batch job finished"
                );
            })
            .await;
        });

        Ok(initial)
    }
}

/// Resolves cover art & metadata for a single item (with optional custom search query & audio tag embedding).
pub fn fetch_single_item_blocking(
    db: &Database,
    cache_root: &Path,
    media_id: &str,
    custom_query: Option<String>,
    force_online: bool,
    embed_in_audio_tags: bool,
    watcher_suppressor: Option<&WatcherSuppressor>,
) -> Result<SingleFetchResult, String> {
    let detail = db.get_media_detail(media_id).map_err(|e| e.to_string())?;
    let primary_path = detail
        .files
        .first()
        .or_else(|| {
            detail
                .seasons
                .first()
                .and_then(|s| s.episodes.first())
                .and_then(|e| e.files.first())
        })
        .map(|f| PathBuf::from(&f.absolute_path));

    let fetcher = OnlineMetadataFetcher::new(cache_root);
    let req = CoverLookupRequest {
        media_id: media_id.to_string(),
        kind: detail.item.kind.clone(),
        title: detail.item.title.clone(),
        artist_or_author: detail.item.artist_or_author.clone(),
        release_year: detail.item.release_year,
        primary_file_path: primary_path,
        episode_count: detail.item.episode_count,
        custom_query: custom_query.clone(),
        force_online: force_online || custom_query.is_some(),
    };

    let Some(meta) = fetcher.resolve_cover(&req) else {
        return Ok(SingleFetchResult {
            updated: false,
            source: None,
            embed_summary: None,
        });
    };

    let p = meta.poster_path.as_ref().map(|x| x.to_string_lossy().to_string());
    let b = meta.backdrop_path.as_ref().map(|x| x.to_string_lossy().to_string());
    let l = meta.logo_path.as_ref().map(|x| x.to_string_lossy().to_string());

    db.update_media_item_fetched_metadata(
        media_id,
        &meta.source,
        p.as_deref(),
        b.as_deref(),
        l.as_deref(),
        meta.overview.as_deref(),
        meta.release_year,
        &meta.genres,
    )
    .map_err(|e| e.to_string())?;

    let embed_summary = if embed_in_audio_tags
        && matches!(detail.item.kind.as_str(), "music" | "audiobook")
    {
        let mut cache = HashMap::new();
        Some(embed_item_audio_covers(
            db,
            &fetcher,
            media_id,
            meta.poster_path.as_deref(),
            force_online,
            &mut cache,
            watcher_suppressor,
        ))
    } else {
        None
    };

    Ok(SingleFetchResult {
        updated: true,
        source: Some(meta.source),
        embed_summary,
    })
}

/// Embeds cover art directly into all online audio files (`.mp3` ID3v2.3, `.flac`, `.m4a`, `.m4b`,
/// `.ogg`, `.opus`) belonging to a `music` or `audiobook` item and atomically updates SQLite
/// file size, mtime, and BLAKE3 quick-hash so scans stay instant and watch/listen progress stays intact.
pub fn embed_item_audio_covers(
    db: &Database,
    fetcher: &OnlineMetadataFetcher,
    media_id: &str,
    explicit_poster_path: Option<&Path>,
    force_overwrite: bool,
    track_cover_cache: &mut HashMap<String, Option<Vec<u8>>>,
    watcher_suppressor: Option<&WatcherSuppressor>,
) -> AudioEmbedSummary {
    let mut summary = AudioEmbedSummary::default();
    let Ok(detail) = db.get_media_detail(media_id) else {
        return summary;
    };

    let fallback_poster_path = explicit_poster_path
        .map(PathBuf::from)
        .or_else(|| detail.item.poster_path.as_deref().map(PathBuf::from));
    let fallback_bytes = fallback_poster_path
        .as_deref()
        .filter(|p| p.exists())
        .and_then(|p| std::fs::read(p).ok())
        .filter(|b| b.len() >= 512 && audio_tag::detect_image_ext(b).is_some());

    // Detect loose artist folder (e.g. `E:\Musik\ZZ Top\*.mp3`) vs cohesive album / audiobook
    let is_loose_artist_folder = detail.item.kind == "music"
        && detail.files.len() > 1
        && detail
            .item
            .artist_or_author
            .as_deref()
            .map(|a| a.eq_ignore_ascii_case(&detail.item.title))
            .unwrap_or(false);

    for f in &detail.files {
        if f.availability != "online" {
            continue;
        }
        let path = PathBuf::from(&f.absolute_path);
        if !path.exists() {
            continue;
        }
        if !audio_tag::supports_cover_embedding(&path) {
            summary.unsupported += 1;
            continue;
        }

        // Fast skip if file already has embedded cover and !force_overwrite
        if !force_overwrite {
            if let Some(info) = audio_tag::read_audio_tags(&path, false) {
                if info.has_cover {
                    summary.skipped += 1;
                    continue;
                }
            }
        }

        // Choose cover bytes: track-specific for loose artist folders (cached per album/track),
        // falling back cleanly to the album/audiobook/artist cover!
        let track_specific: Option<Vec<u8>> = if is_loose_artist_folder {
            let tag = audio_tag::read_audio_tags(&path, false);
            let artist = tag
                .as_ref()
                .and_then(|t| t.artist.clone())
                .or_else(|| detail.item.artist_or_author.clone())
                .unwrap_or_else(|| detail.item.title.clone());
            let album = tag.as_ref().and_then(|t| t.album.clone());
            let title = tag.as_ref().and_then(|t| t.title.clone()).or_else(|| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .map(String::from)
            });

            let cache_key = format!(
                "{}|{}|{}",
                artist.to_ascii_lowercase(),
                album.as_deref().unwrap_or("").to_ascii_lowercase(),
                if album.is_some() {
                    ""
                } else {
                    title.as_deref().unwrap_or("")
                }
                .to_ascii_lowercase()
            );

            if let Some(cached) = track_cover_cache.get(&cache_key) {
                cached.clone()
            } else {
                let fetched = fetcher.fetch_track_cover_bytes(
                    &artist,
                    album.as_deref(),
                    title.as_deref(),
                );
                // Keep per-batch cache bounded to ~250 covers (~15 MB)
                if track_cover_cache.len() > 250 {
                    track_cover_cache.clear();
                }
                track_cover_cache.insert(cache_key, fetched.clone());
                if fetched.is_some() {
                    std::thread::sleep(Duration::from_millis(120));
                }
                fetched
            }
        } else {
            None
        };

        let Some(cover_bytes) = track_specific.as_deref().or(fallback_bytes.as_deref()) else {
            summary.failed += 1;
            continue;
        };

        // Suppress watcher events for this exact file BEFORE/AFTER tag write so we never trigger an HDD rescan storm!
        if let Some(sup) = watcher_suppressor {
            sup.suppress_path(&path, Duration::from_secs(20));
        }
        match audio_tag::embed_cover_into_audio_file(&path, cover_bytes, force_overwrite) {
            Ok(EmbedOutcome::Embedded) => {
                if let Some(sup) = watcher_suppressor {
                    sup.suppress_path(&path, Duration::from_secs(20));
                }
                // Immediately refresh SQLite size, mtime & BLAKE3 quick-hash so scans stay instant!
                if let (Ok(md), Ok(new_hash)) = (std::fs::metadata(&path), compute_quick_hash(&path)) {
                    let new_size = md.len() as i64;
                    let new_mtime = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(f.mtime_unix);
                    if let Err(e) = db.update_file_after_tag_write(
                        &f.id,
                        &f.content_hash,
                        &new_hash,
                        new_size,
                        new_mtime,
                    ) {
                        warn!(file = %path.display(), error = %e, "Failed to update DB hash after tag embed");
                    }
                }
                summary.embedded += 1;
            }
            Ok(EmbedOutcome::SkippedAlreadyHasCover) => {
                summary.skipped += 1;
            }
            Ok(EmbedOutcome::UnsupportedFormat) => {
                summary.unsupported += 1;
            }
            Err(e) => {
                debug!(file = %path.display(), error = %e, "Audio tag cover embed failed");
                summary.failed += 1;
            }
        }
    }

    summary
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
