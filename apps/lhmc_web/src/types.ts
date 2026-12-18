export type MediaKind =
  | 'movie'
  | 'series'
  | 'anime'
  | 'music'
  | 'music_video'
  | 'book'
  | 'audiobook'
  | 'photo'
  | 'home_video'
  | 'audio';

export interface ProfileRef {
  id: string;
  name: string;
  avatar_key: string;
  avatar_color: string;
  is_group: boolean;
  is_kids: boolean;
}

export interface KidsParentalSettings {
  policy: 'allowlist' | 'filter' | string;
  allowed_kinds: string[];
  blocked_genres: string[];
  daily_limit_minutes: number | null;
  bedtime_start: string | null;
  bedtime_end: string | null;
  allowed_item_ids: string[];
  blocked_item_ids: string[];
}

export interface KidsParentalStatus {
  profile_id: string;
  is_kids: boolean;
  daily_limit_minutes: number | null;
  watched_seconds_today: number;
  bonus_minutes_today: number;
  remaining_seconds: number | null;
  bedtime_start: string | null;
  bedtime_end: string | null;
  is_bedtime_blocked: boolean;
  playback_allowed: boolean;
  block_reason: string | null;
}

export interface ProfileRecord {
  id: string;
  name: string;
  avatar_key: string;
  avatar_color: string;
  is_group: boolean;
  is_kids: boolean;
  kids_settings: KidsParentalSettings | null;
  members: ProfileRef[];
  linked_groups: ProfileRef[];
  created_at: number;
  updated_at: number;
}

export interface CreateProfileInput {
  name: string;
  avatar_key?: string;
  avatar_color?: string;
  is_group?: boolean;
  is_kids?: boolean;
  member_ids?: string[];
  kids_policy?: 'allowlist' | 'filter';
  kids_allowed_kinds?: string[];
  kids_blocked_genres?: string[];
  kids_daily_limit_minutes?: number | null;
  kids_bedtime_start?: string | null;
  kids_bedtime_end?: string | null;
  parental_pin?: string | null;
}

export interface UpdateProfileInput {
  name?: string;
  avatar_key?: string;
  avatar_color?: string;
  member_ids?: string[];
  is_kids?: boolean;
  kids_policy?: 'allowlist' | 'filter';
  kids_allowed_kinds?: string[];
  kids_blocked_genres?: string[];
  kids_daily_limit_minutes?: number | null;
  kids_bedtime_start?: string | null;
  kids_bedtime_end?: string | null;
}

export interface ParentalPinState {
  pin_configured: boolean;
  has_kids_profiles: boolean;
  pin_required_for_adults: boolean;
}

export interface UserRating {
  media_item_id: string;
  score_10: number | null;
  is_favorite: boolean;
  is_masterpiece: boolean;
  notes: string | null;
  rated_at_ms: number;
  updated_at_ms: number;
}

export interface MemberRatingInput {
  profile_id: string;
  score_10: number | null;
  is_favorite: boolean;
  is_masterpiece: boolean;
  notes: string | null;
}

export interface ProfileRatingEntry {
  profile_id: string;
  profile_name: string;
  avatar_key: string;
  avatar_color: string;
  score_10: number | null;
  is_favorite: boolean;
  is_masterpiece: boolean;
  notes: string | null;
}

export interface LinkedWatchlistBadge {
  profile_id: string;
  profile_name: string;
  avatar_key: string;
  avatar_color: string;
  playlist_id: string;
  playlist_name: string;
}

export interface PlaylistSummary {
  id: string;
  profile_id: string;
  profile_name: string;
  avatar_key: string;
  avatar_color: string;
  is_group_profile: boolean;
  name: string;
  is_watchlist: boolean;
  item_count: number;
}

export interface PlaylistDetail {
  playlist: PlaylistSummary;
  items: MediaItemSummary[];
}

export interface ProfilePlaylistsResponse {
  own: PlaylistDetail[];
  linked_groups: PlaylistDetail[];
}

export interface LinkedWatchlistShelf {
  profile_id: string;
  profile_name: string;
  avatar_key: string;
  avatar_color: string;
  playlist_id: string;
  playlist_name: string;
  items: MediaItemSummary[];
}

export interface FranchiseSummary {
  key: string;
  title: string;
  primary_kind: MediaKind;
  kinds: MediaKind[];
  item_count: number;
  total_episodes: number;
  year_start: number | null;
  year_end: number | null;
  poster_media_id: string;
  poster_updated_at: number;
  backdrop_media_id: string | null;
  has_online_files: boolean;
  average_rating: number | null;
  in_my_watchlist: boolean;
  linked_group_watchlists: LinkedWatchlistBadge[];
  items: MediaItemSummary[];
}

export interface FranchiseDetail {
  key: string;
  title: string;
  kinds: MediaKind[];
  poster_media_id: string;
  poster_updated_at: number;
  backdrop_media_id: string | null;
  parts: MediaItemDetail[];
}

export interface BookGroupSummary {
  key: string;
  mode: 'series' | 'author' | string;
  title: string;
  author_hint: string | null;
  book_count: number;
  poster_media_id: string;
  poster_updated_at: number;
  has_online_files: boolean;
  average_rating: number | null;
  in_my_watchlist: boolean;
  linked_group_watchlists: LinkedWatchlistBadge[];
  sample_titles: string[];
}

export type BookCatalogEntry =
  | { entry_type: 'group'; group: BookGroupSummary }
  | { entry_type: 'item'; item: MediaItemSummary };

export interface GroupedBookCatalogResponse {
  mode: 'series' | 'author' | string;
  total_books: number;
  total_entries: number;
  series_count: number;
  offset: number;
  limit: number;
  entries: BookCatalogEntry[];
}

export interface BookGroupPart {
  book_number: number | null;
  item: MediaItemSummary;
  primary_file_name: string | null;
  file_extension: string | null;
  file_size_bytes: number;
}

export interface BookGroupDetail {
  key: string;
  mode: 'series' | 'author' | string;
  title: string;
  author_hint: string | null;
  total_books: number;
  filtered_books: number;
  offset: number;
  limit: number;
  poster_media_id: string;
  poster_updated_at: number;
  books: BookGroupPart[];
  all_item_ids: string[];
}

export interface WatchProgressRecord {
  content_hash: string;
  media_item_id: string | null;
  episode_id: string | null;
  position_ms: number;
  duration_ms: number;
  locator: string | null;
  progress_percent: number | null;
  completed: boolean;
  play_count: number;
  manual_override: boolean;
  last_audio_stream_idx: number | null;
  last_sub_stream_idx: number | null;
  last_external_sub_id: string | null;
  last_device_id: string | null;
  client_updated_at_ms: number;
  server_received_at_ms: number;
  sync_version: number;
}

export interface MediaItemSummary {
  id: string;
  kind: MediaKind;
  canonical_key: string;
  title: string;
  original_title: string | null;
  sort_title: string;
  artist_or_author: string | null;
  collection_name: string | null;
  release_year: number | null;
  overview: string | null;
  genres: string[];
  poster_path: string | null;
  backdrop_path: string | null;
  logo_path: string | null;
  folder_watched_hint: boolean;
  has_online_files: boolean;
  added_at: number;
  updated_at: number;
  file_count: number;
  episode_count: number;
  primary_file_id: string | null;
  rating: UserRating | null;
  latest_progress: WatchProgressRecord | null;
  in_my_watchlist: boolean;
  linked_group_watchlists: LinkedWatchlistBadge[];
  member_ratings: ProfileRatingEntry[];
  franchise_key: string | null;
  franchise_title: string | null;
  franchise_count: number;
}

export interface ExternalSubtitleRecord {
  id: string;
  media_file_id: string;
  relative_path: string;
  absolute_path: string;
  format: string;
  language_code: string | null;
  title: string | null;
  is_forced: boolean;
  is_sdh: boolean;
}

export interface MediaFileRecord {
  id: string;
  storage_source_id: string;
  media_item_id: string;
  episode_id: string | null;
  relative_path: string;
  absolute_path: string;
  file_name: string;
  extension: string;
  size_bytes: number;
  mtime_unix: number;
  content_hash: string;
  availability: 'online' | 'offline' | 'missing';
  media_role: string;
  companion_preview_path: string | null;
  companion_preview_size: number | null;
  track_number: number | null;
  disc_number: number | null;
  release_group: string | null;
  resolution_label: string | null;
  video_codec_hint: string | null;
  source_hint: string | null;
  edition_tag: string | null;
  container_format: string | null;
  duration_ms: number | null;
  bitrate_bps: number | null;
  width: number | null;
  height: number | null;
  video_codec: string | null;
  video_profile: string | null;
  video_bit_depth: number | null;
  hdr_format: string | null;
  streams_json: string;
  chapters_json: string;
  extra_meta_json: string;
  ffprobe_probed_at: number | null;
  external_subtitles: ExternalSubtitleRecord[];
}

export interface EpisodeDetail {
  id: string;
  season_number: number;
  episode_number: number;
  episode_end_number: number | null;
  episode_sub_number: number | null;
  absolute_number: number | null;
  special_tag: string | null;
  title: string | null;
  thumb_path: string | null;
  runtime_ms: number | null;
  files: MediaFileRecord[];
  progress: WatchProgressRecord | null;
}

export interface SeasonDetail {
  id: string;
  season_number: number;
  title: string | null;
  poster_path: string | null;
  episodes: EpisodeDetail[];
}

export interface TrackPreferences {
  media_item_id: string;
  preferred_audio_lang: string | null;
  preferred_audio_title: string | null;
  preferred_sub_lang: string | null;
  preferred_sub_format: string | null;
  subtitles_enabled: boolean;
  updated_at_ms: number;
}

export interface MediaItemDetail {
  item: MediaItemSummary;
  preferences: TrackPreferences | null;
  tags: string[];
  files: MediaFileRecord[];
  seasons: SeasonDetail[];
}

export interface ContinueWatchingItem {
  media: MediaItemSummary;
  episode_id: string | null;
  season_number: number | null;
  episode_number: number | null;
  episode_title: string | null;
  progress: WatchProgressRecord;
}

export interface HomeShelves {
  active_profile: ProfileRecord;
  continue_watching: ContinueWatchingItem[];
  my_watchlist: MediaItemSummary[];
  linked_watchlists: LinkedWatchlistShelf[];
  franchises: FranchiseSummary[];
  recently_added: MediaItemSummary[];
  top_rated: MediaItemSummary[];
  movies: MediaItemSummary[];
  series: MediaItemSummary[];
  anime: MediaItemSummary[];
  music: MediaItemSummary[];
  music_videos: MediaItemSummary[];
  books: MediaItemSummary[];
  audiobooks: MediaItemSummary[];
  photos: MediaItemSummary[];
  home_videos: MediaItemSummary[];
  audio_recordings: MediaItemSummary[];
}

export interface StorageSource {
  id: string;
  name: string;
  root_path: string;
  source_kind: string;
  library_type: string;
  is_hdd: boolean;
  watch_enabled: boolean;
  is_online: boolean;
  last_seen_online_at: number | null;
  last_scan_started_at: number | null;
  last_scan_finished_at: number | null;
  last_scan_error: string | null;
}

export interface PairingInfo {
  server_id: string;
  server_name: string;
  version: string;
  mdns_service_type: string;
  mdns_active: boolean;
  local_urls: string[];
  pairing_uri: string;
}

export interface HardwareCapabilities {
  ffmpeg_available: boolean;
  ffprobe_available: boolean;
  h264_encoders: string[];
  hevc_encoders: string[];
  preferred_h264_encoder: string;
  preferred_hevc_encoder: string | null;
}

export interface ServerCapabilities {
  version: string;
  hardware: HardwareCapabilities;
  supported_media_kinds: string[];
  raw_jpeg_dedup_enabled: boolean;
  hdd_sequential_io_enabled: boolean;
}

export interface LibraryStats {
  total_items: number;
  total_files: number;
  online_files: number;
  offline_files: number;
  total_size_bytes: number;
  raw_jpeg_paired_count: number;
  by_kind: Record<string, number>;
}

export interface LiveSourceScanProgress {
  source_id: string;
  source_name: string;
  phase: string;
  files_total: number;
  files_processed: number;
  files_added: number;
  started_at_ms: number;
}

export interface ArtworkKindCoverage {
  kind: string;
  total: number;
  with_poster: number;
  with_backdrop: number;
}

export interface ArtworkJobStatus {
  running: boolean;
  kinds: string[];
  embed_in_audio_tags: boolean;
  total: number;
  processed: number;
  updated: number;
  local_extracted: number;
  online_fetched: number;
  embedded_audio_files: number;
  skipped_audio_files: number;
  failed: number;
  current_kind: string | null;
  current_title: string | null;
  started_at_ms: number | null;
  finished_at_ms: number | null;
}

export interface MetadataStatusResponse {
  job: ArtworkJobStatus;
  coverage: ArtworkKindCoverage[];
}

export interface AudioEmbedSummary {
  embedded: number;
  skipped: number;
  unsupported: number;
  failed: number;
}

export interface SingleFetchResult {
  updated: boolean;
  source: string | null;
  embed_summary: AudioEmbedSummary | null;
}

export interface MediaStreamTrack {
  index: number;
  codec_type: string;
  codec_name: string;
  language: string | null;
  title: string | null;
  channels: number | null;
  is_default: boolean;
  is_forced: boolean;
  filename: string | null;
}

export interface PlaybackDecision {
  mode: 'direct_play' | 'direct_stream_remux' | 'hardware_transcode';
  reason: string;
  video_copy: boolean;
  audio_copy: boolean;
  video_encoder: string | null;
  source_video_codec?: string | null;
  selected_audio_index: number | null;
  selected_subtitle_index: number | null;
  selected_external_subtitle: ExternalSubtitleRecord | null;
  subtitle_delivery: 'none' | 'native' | 'jassub_wasm' | 'web_vtt' | 'burn_in';
  audio_tracks: MediaStreamTrack[];
  subtitle_tracks: MediaStreamTrack[];
  font_attachments: MediaStreamTrack[];
}

export interface PlaybackSessionResponse {
  media_file_id: string;
  content_hash: string;
  stream_url: string;
  hls_session_id: string | null;
  decision: PlaybackDecision;
  duration_ms: number | null;
  resume_position_ms: number;
  resume_locator: string | null;
  subtitle_url: string | null;
  font_urls: string[];
  preview_url: string;
}

export interface EpubChapterInfo {
  index: number;
  title: string;
  href: string;
  text_chars: number;
}

export interface EpubReaderManifest {
  title: string;
  author: string | null;
  language: string | null;
  chapter_count: number;
  total_text_chars: number;
  chapters: EpubChapterInfo[];
}

export interface EpubChapterContent {
  index: number;
  title: string;
  chapter_count: number;
  html: string;
}

export class ParentalBlockedError extends Error {
  public readonly status: KidsParentalStatus;
  constructor(message: string, status: KidsParentalStatus) {
    super(message);
    this.name = 'ParentalBlockedError';
    this.status = status;
  }
}

export interface GenreCount {
  genre: string;
  count: number;
}

export interface MediaSegment {
  id: string;
  media_file_id: string;
  segment_type: 'recap' | 'intro' | 'outro' | 'credits' | string;
  start_ms: number;
  end_ms: number;
  source: string;
  confidence: number;
  label: string | null;
}

export interface MediaSegmentInput {
  segment_type: 'recap' | 'intro' | 'outro' | 'credits';
  start_ms: number;
  end_ms: number;
  source?: string;
  confidence?: number;
  label?: string | null;
}

export interface VideoCropRect {
  video_width: number;
  video_height: number;
  crop_w: number;
  crop_h: number;
  crop_x: number;
  crop_y: number;
  has_letterbox: boolean;
  recommended_scale: number;
}

export interface VideoAnalysisRecord {
  media_file_id: string;
  crop: VideoCropRect | null;
  segments: MediaSegment[];
  crop_detected_at: number | null;
  segments_analyzed_at: number | null;
}

export interface MusicAlbumSummary {
  key: string;
  album: string;
  artist: string;
  media_item_id: string;
  cover_file_id: string | null;
  track_count: number;
  year: number | null;
  genres: string[];
  updated_at: number;
}

export interface MusicTagIndexResponse {
  started: boolean;
  running: boolean;
  remaining_artists: number;
}

export interface ParsedMusicTrackMeta {
  album?: string;
  genre?: string;
  title?: string;
  artist?: string;
  year?: number;
  has_cover?: boolean;
}
