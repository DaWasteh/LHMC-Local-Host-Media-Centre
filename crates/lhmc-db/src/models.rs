use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageSource {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub source_kind: String,
    pub library_type: String,
    pub is_hdd: bool,
    pub volume_fingerprint: Option<String>,
    pub watch_enabled: bool,
    pub is_online: bool,
    pub last_seen_online_at: Option<i64>,
    pub last_scan_started_at: Option<i64>,
    pub last_scan_finished_at: Option<i64>,
    pub last_scan_error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateStorageSource {
    pub name: String,
    pub root_path: String,
    #[serde(default = "default_source_kind")]
    pub source_kind: String,
    #[serde(default = "default_library_type")]
    pub library_type: String,
    #[serde(default = "default_true")]
    pub is_hdd: bool,
    #[serde(default = "default_true")]
    pub watch_enabled: bool,
}

fn default_source_kind() -> String {
    "local_disk".to_string()
}

fn default_library_type() -> String {
    "mixed".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItemSummary {
    pub id: String,
    pub kind: String,
    pub canonical_key: String,
    pub title: String,
    pub original_title: Option<String>,
    pub sort_title: String,
    pub artist_or_author: Option<String>,
    pub collection_name: Option<String>,
    pub release_year: Option<i64>,
    pub overview: Option<String>,
    pub genres: Vec<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub logo_path: Option<String>,
    pub folder_watched_hint: bool,
    pub has_online_files: bool,
    pub added_at: i64,
    pub updated_at: i64,
    pub file_count: i64,
    pub episode_count: i64,
    pub primary_file_id: Option<String>,
    pub rating: Option<UserRating>,
    pub latest_progress: Option<WatchProgressRecord>,
    #[serde(default)]
    pub in_my_watchlist: bool,
    #[serde(default)]
    pub linked_group_watchlists: Vec<LinkedWatchlistBadge>,
    #[serde(default)]
    pub member_ratings: Vec<ProfileRatingEntry>,
    #[serde(default)]
    pub franchise_key: Option<String>,
    #[serde(default)]
    pub franchise_title: Option<String>,
    #[serde(default)]
    pub franchise_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItemDetail {
    pub item: MediaItemSummary,
    pub preferences: Option<TrackPreferences>,
    pub tags: Vec<String>,
    pub files: Vec<MediaFileRecord>,
    pub seasons: Vec<SeasonDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonDetail {
    pub id: String,
    pub season_number: i64,
    pub title: Option<String>,
    pub poster_path: Option<String>,
    pub episodes: Vec<EpisodeDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpisodeDetail {
    pub id: String,
    pub season_number: i64,
    pub episode_number: i64,
    pub episode_end_number: Option<i64>,
    pub episode_sub_number: Option<i64>,
    pub absolute_number: Option<i64>,
    pub special_tag: Option<String>,
    pub title: Option<String>,
    pub thumb_path: Option<String>,
    pub runtime_ms: Option<i64>,
    pub files: Vec<MediaFileRecord>,
    pub progress: Option<WatchProgressRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFileRecord {
    pub id: String,
    pub storage_source_id: String,
    pub media_item_id: String,
    pub episode_id: Option<String>,
    pub relative_path: String,
    pub absolute_path: String,
    pub file_name: String,
    pub extension: String,
    pub size_bytes: i64,
    pub mtime_unix: i64,
    pub content_hash: String,
    pub availability: String,
    pub media_role: String,
    pub companion_preview_path: Option<String>,
    pub companion_preview_size: Option<i64>,
    pub track_number: Option<i64>,
    pub disc_number: Option<i64>,
    pub release_group: Option<String>,
    pub resolution_label: Option<String>,
    pub video_codec_hint: Option<String>,
    pub source_hint: Option<String>,
    pub edition_tag: Option<String>,
    pub container_format: Option<String>,
    pub duration_ms: Option<i64>,
    pub bitrate_bps: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub video_codec: Option<String>,
    pub video_profile: Option<String>,
    pub video_bit_depth: Option<i64>,
    pub hdr_format: Option<String>,
    pub streams_json: String,
    pub chapters_json: String,
    pub extra_meta_json: String,
    pub ffprobe_probed_at: Option<i64>,
    pub external_subtitles: Vec<ExternalSubtitleRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalSubtitleRecord {
    pub id: String,
    pub media_file_id: String,
    pub relative_path: String,
    pub absolute_path: String,
    pub format: String,
    pub language_code: Option<String>,
    pub title: Option<String>,
    pub is_forced: bool,
    pub is_sdh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchProgressRecord {
    pub content_hash: String,
    pub media_item_id: Option<String>,
    pub episode_id: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub locator: Option<String>,
    pub progress_percent: Option<f64>,
    pub completed: bool,
    pub play_count: i64,
    pub manual_override: bool,
    pub last_audio_stream_idx: Option<i64>,
    pub last_sub_stream_idx: Option<i64>,
    pub last_external_sub_id: Option<String>,
    pub last_device_id: Option<String>,
    pub client_updated_at_ms: i64,
    pub server_received_at_ms: i64,
    pub sync_version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchProgressUpsert {
    pub content_hash: String,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default)]
    pub locator: Option<String>,
    #[serde(default)]
    pub progress_percent: Option<f64>,
    #[serde(default)]
    pub completed: Option<bool>,
    #[serde(default)]
    pub manual_override: bool,
    pub last_audio_stream_idx: Option<i64>,
    pub last_sub_stream_idx: Option<i64>,
    pub last_external_sub_id: Option<String>,
    pub device_id: Option<String>,
    /// Client UTC timestamp in milliseconds (supports offline changes syncing later).
    pub client_updated_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressSyncResult {
    pub applied: usize,
    pub skipped_stale: usize,
    pub current_sync_version: i64,
    pub delta_records: Vec<WatchProgressRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackPreferences {
    pub media_item_id: String,
    pub preferred_audio_lang: Option<String>,
    pub preferred_audio_title: Option<String>,
    pub preferred_sub_lang: Option<String>,
    pub preferred_sub_format: Option<String>,
    pub subtitles_enabled: bool,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TrackPreferencesUpsert {
    pub preferred_audio_lang: Option<String>,
    pub preferred_audio_title: Option<String>,
    pub preferred_sub_lang: Option<String>,
    pub preferred_sub_format: Option<String>,
    #[serde(default = "default_true")]
    pub subtitles_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRating {
    pub media_item_id: String,
    /// Personal score 1.0..=10.0 in 0.5 increments (also maps cleanly to 5-star UI).
    pub score_10: Option<f64>,
    pub is_favorite: bool,
    pub is_masterpiece: bool,
    pub notes: Option<String>,
    pub rated_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MemberRatingInput {
    pub profile_id: String,
    pub score_10: Option<f64>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub is_masterpiece: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserRatingUpsert {
    pub score_10: Option<f64>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub is_masterpiece: bool,
    pub notes: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// When watching together (Duo/Group profile OR co-watch selection), supply one entry per person
    /// so every participating household member's personal score is recorded individually!
    #[serde(default)]
    pub member_ratings: Option<Vec<MemberRatingInput>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRef {
    pub id: String,
    pub name: String,
    pub avatar_key: String,
    pub avatar_color: String,
    pub is_group: bool,
    #[serde(default)]
    pub is_kids: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KidsParentalSettings {
    pub policy: String, // "allowlist" | "filter"
    pub allowed_kinds: Vec<String>,
    pub blocked_genres: Vec<String>,
    pub daily_limit_minutes: Option<i64>,
    pub bedtime_start: Option<String>,
    pub bedtime_end: Option<String>,
    pub allowed_item_ids: Vec<String>,
    pub blocked_item_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KidsParentalStatus {
    pub profile_id: String,
    pub is_kids: bool,
    pub daily_limit_minutes: Option<i64>,
    pub watched_seconds_today: i64,
    pub bonus_minutes_today: i64,
    pub remaining_seconds: Option<i64>,
    pub bedtime_start: Option<String>,
    pub bedtime_end: Option<String>,
    pub is_bedtime_blocked: bool,
    pub playback_allowed: bool,
    pub block_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub id: String,
    pub name: String,
    pub avatar_key: String,
    pub avatar_color: String,
    pub is_group: bool,
    pub is_kids: bool,
    pub kids_settings: Option<KidsParentalSettings>,
    pub members: Vec<ProfileRef>,
    pub linked_groups: Vec<ProfileRef>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateProfileInput {
    pub name: String,
    #[serde(default = "default_avatar_key")]
    pub avatar_key: String,
    #[serde(default = "default_avatar_color")]
    pub avatar_color: String,
    #[serde(default)]
    pub is_group: bool,
    #[serde(default)]
    pub is_kids: bool,
    #[serde(default)]
    pub member_ids: Vec<String>,
    #[serde(default)]
    pub kids_policy: Option<String>,
    #[serde(default)]
    pub kids_allowed_kinds: Option<Vec<String>>,
    #[serde(default)]
    pub kids_blocked_genres: Option<Vec<String>>,
    #[serde(default)]
    pub kids_daily_limit_minutes: Option<i64>,
    #[serde(default)]
    pub kids_bedtime_start: Option<String>,
    #[serde(default)]
    pub kids_bedtime_end: Option<String>,
    /// Optional 4+ digit parent PIN automatically configured when creating the first Kids profile!
    #[serde(default)]
    pub parental_pin: Option<String>,
}

fn default_avatar_key() -> String {
    "🎬".into()
}

fn default_avatar_color() -> String {
    "#e50914".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateProfileInput {
    pub name: Option<String>,
    pub avatar_key: Option<String>,
    pub avatar_color: Option<String>,
    pub member_ids: Option<Vec<String>>,
    pub is_kids: Option<bool>,
    pub kids_policy: Option<String>,
    pub kids_allowed_kinds: Option<Vec<String>>,
    pub kids_blocked_genres: Option<Vec<String>>,
    pub kids_daily_limit_minutes: Option<Option<i64>>,
    pub kids_bedtime_start: Option<Option<String>>,
    pub kids_bedtime_end: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParentalPinState {
    pub pin_configured: bool,
    pub has_kids_profiles: bool,
    /// Only true when BOTH a Kids profile exists AND a parent PIN is configured!
    pub pin_required_for_adults: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRatingEntry {
    pub profile_id: String,
    pub profile_name: String,
    pub avatar_key: String,
    pub avatar_color: String,
    pub score_10: Option<f64>,
    pub is_favorite: bool,
    pub is_masterpiece: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkedWatchlistBadge {
    pub profile_id: String,
    pub profile_name: String,
    pub avatar_key: String,
    pub avatar_color: String,
    pub playlist_id: String,
    pub playlist_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub avatar_key: String,
    pub avatar_color: String,
    pub is_group_profile: bool,
    pub name: String,
    pub is_watchlist: bool,
    pub item_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistDetail {
    pub playlist: PlaylistSummary,
    pub items: Vec<MediaItemSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfilePlaylistsResponse {
    pub own: Vec<PlaylistDetail>,
    pub linked_groups: Vec<PlaylistDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkedWatchlistShelf {
    pub profile_id: String,
    pub profile_name: String,
    pub avatar_key: String,
    pub avatar_color: String,
    pub playlist_id: String,
    pub playlist_name: String,
    pub items: Vec<MediaItemSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FranchiseSummary {
    pub key: String,
    pub title: String,
    pub primary_kind: String,
    pub kinds: Vec<String>,
    pub item_count: usize,
    pub total_episodes: i64,
    pub year_start: Option<i64>,
    pub year_end: Option<i64>,
    pub poster_media_id: String,
    pub poster_updated_at: i64,
    pub backdrop_media_id: Option<String>,
    pub has_online_files: bool,
    pub average_rating: Option<f64>,
    pub in_my_watchlist: bool,
    pub linked_group_watchlists: Vec<LinkedWatchlistBadge>,
    pub items: Vec<MediaItemSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FranchiseDetail {
    pub key: String,
    pub title: String,
    pub kinds: Vec<String>,
    pub poster_media_id: String,
    pub poster_updated_at: i64,
    pub backdrop_media_id: Option<String>,
    pub parts: Vec<MediaItemDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookGroupSummary {
    pub key: String,
    pub mode: String, // "series" | "author"
    pub title: String,
    pub author_hint: Option<String>,
    pub book_count: usize,
    pub poster_media_id: String,
    pub poster_updated_at: i64,
    pub has_online_files: bool,
    pub average_rating: Option<f64>,
    pub in_my_watchlist: bool,
    pub linked_group_watchlists: Vec<LinkedWatchlistBadge>,
    pub sample_titles: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "entry_type", rename_all = "snake_case")]
pub enum BookCatalogEntry {
    Group { group: BookGroupSummary },
    Item { item: Box<MediaItemSummary> },
}

/// Lightweight primary-key artwork lookup record (~0.1 ms, zero joins/scans!).
#[derive(Debug, Clone)]
pub struct MediaArtworkInfo {
    pub id: String,
    pub kind: String,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub logo_path: Option<String>,
    pub updated_at: i64,
    pub primary_file_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupedBookCatalogResponse {
    pub mode: String,
    pub total_books: usize,
    pub total_entries: usize,
    pub series_count: usize,
    pub offset: usize,
    pub limit: usize,
    pub entries: Vec<BookCatalogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookGroupPart {
    pub book_number: Option<i64>,
    pub item: MediaItemSummary,
    pub primary_file_name: Option<String>,
    pub file_extension: Option<String>,
    pub file_size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookGroupDetail {
    pub key: String,
    pub mode: String,
    pub title: String,
    pub author_hint: Option<String>,
    pub total_books: usize,
    pub filtered_books: usize,
    pub offset: usize,
    pub limit: usize,
    pub poster_media_id: String,
    pub poster_updated_at: i64,
    pub books: Vec<BookGroupPart>,
    pub all_item_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MediaQueryFilter {
    pub kind: Option<String>,
    pub q: Option<String>,
    pub genre: Option<String>,
    pub collection: Option<String>,
    pub artist: Option<String>,
    pub min_rating: Option<f64>,
    pub favorite_only: Option<bool>,
    pub include_offline: Option<bool>,
    /// Sort mode: `title_asc`, `title_desc`, `added_desc`, `year_desc`, `rating_desc`, `episodes_desc`
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ReparseFileRow {
    pub file_id: String,
    pub storage_source_id: String,
    pub source_root_path: String,
    pub source_library_type: String,
    pub absolute_path: String,
    pub content_hash: String,
    pub current_media_item_id: String,
    pub current_canonical_key: String,
    pub current_episode_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReparseReport {
    pub files_checked: i64,
    pub files_regrouped: i64,
    pub orphan_items_removed: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone)]
pub struct MissingPosterCandidate {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub artist_or_author: Option<String>,
    pub release_year: Option<i64>,
    pub primary_file_path: Option<String>,
    pub episode_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtworkKindCoverage {
    pub kind: String,
    pub total: i64,
    pub with_poster: i64,
    pub with_backdrop: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContinueWatchingItem {
    pub media: MediaItemSummary,
    pub episode_id: Option<String>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub episode_title: Option<String>,
    pub progress: WatchProgressRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeShelves {
    pub active_profile: ProfileRecord,
    pub continue_watching: Vec<ContinueWatchingItem>,
    pub my_watchlist: Vec<MediaItemSummary>,
    pub linked_watchlists: Vec<LinkedWatchlistShelf>,
    pub franchises: Vec<FranchiseSummary>,
    pub recently_added: Vec<MediaItemSummary>,
    pub top_rated: Vec<MediaItemSummary>,
    pub movies: Vec<MediaItemSummary>,
    pub series: Vec<MediaItemSummary>,
    pub anime: Vec<MediaItemSummary>,
    pub music: Vec<MediaItemSummary>,
    pub music_videos: Vec<MediaItemSummary>,
    pub books: Vec<MediaItemSummary>,
    pub audiobooks: Vec<MediaItemSummary>,
    pub photos: Vec<MediaItemSummary>,
    pub home_videos: Vec<MediaItemSummary>,
    pub audio_recordings: Vec<MediaItemSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryStats {
    pub total_items: i64,
    pub total_files: i64,
    pub online_files: i64,
    pub offline_files: i64,
    pub total_size_bytes: i64,
    pub raw_jpeg_paired_count: i64,
    pub by_kind: std::collections::BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanRunRecord {
    pub id: String,
    pub storage_source_id: Option<String>,
    pub trigger: String,
    pub status: String,
    pub files_scanned: i64,
    pub files_added: i64,
    pub files_updated: i64,
    pub files_moved: i64,
    pub files_marked_offline: i64,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpsertScannedFileInput {
    pub storage_source_id: String,
    pub kind: String,
    pub canonical_key: String,
    pub title: String,
    pub sort_title: String,
    pub artist_or_author: Option<String>,
    pub collection_name: Option<String>,
    pub genres: Vec<String>,
    pub folder_watched_hint: bool,
    pub release_year: Option<i64>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub episode_end_number: Option<i64>,
    pub episode_sub_number: Option<i64>,
    pub absolute_number: Option<i64>,
    pub special_tag: Option<String>,
    pub episode_title: Option<String>,
    pub relative_path: String,
    pub absolute_path: String,
    pub file_name: String,
    pub extension: String,
    pub size_bytes: i64,
    pub mtime_unix: i64,
    pub content_hash: String,
    pub media_role: String,
    pub companion_preview_path: Option<String>,
    pub companion_preview_size: Option<i64>,
    pub track_number: Option<i64>,
    pub disc_number: Option<i64>,
    pub extra_meta_json: Option<String>,
    pub release_group: Option<String>,
    pub resolution_label: Option<String>,
    pub video_codec_hint: Option<String>,
    pub source_hint: Option<String>,
    pub edition_tag: Option<String>,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub logo_path: Option<String>,
    pub thumb_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ExternalSubtitleInput {
    pub relative_path: String,
    pub absolute_path: String,
    pub format: String,
    pub language_code: Option<String>,
    pub title: Option<String>,
    pub is_forced: bool,
    pub is_sdh: bool,
    pub size_bytes: i64,
    pub mtime_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExistingFileFingerprint {
    pub id: String,
    pub relative_path: String,
    pub size_bytes: i64,
    pub mtime_unix: i64,
    pub content_hash: String,
    pub availability: String,
    pub companion_preview_path: Option<String>,
    pub companion_preview_size: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpsertFileOutcome {
    Added,
    Updated,
    Moved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenreCount {
    pub genre: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSegment {
    pub id: String,
    pub media_file_id: String,
    /// One of: "recap", "intro", "outro", "credits"
    pub segment_type: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub source: String,
    pub confidence: f64,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSegmentInput {
    pub segment_type: String,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default = "default_segment_source")]
    pub source: String,
    #[serde(default = "default_segment_confidence")]
    pub confidence: f64,
    #[serde(default)]
    pub label: Option<String>,
}

fn default_segment_source() -> String {
    "manual".to_string()
}

fn default_segment_confidence() -> f64 {
    0.95
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoCropRect {
    pub video_width: i64,
    pub video_height: i64,
    pub crop_w: i64,
    pub crop_h: i64,
    pub crop_x: i64,
    pub crop_y: i64,
    pub has_letterbox: bool,
    pub recommended_scale: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoAnalysisRecord {
    pub media_file_id: String,
    pub crop: Option<VideoCropRect>,
    pub segments: Vec<MediaSegment>,
    pub crop_detected_at: Option<i64>,
    pub segments_analyzed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonSiblingFile {
    pub file_id: String,
    pub media_item_id: String,
    pub episode_number: i64,
    pub absolute_path: String,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicAlbumSummary {
    pub key: String,
    pub album: String,
    pub artist: String,
    pub media_item_id: String,
    pub cover_file_id: Option<String>,
    pub track_count: i64,
    pub year: Option<i64>,
    pub genres: Vec<String>,
    pub updated_at: i64,
}
