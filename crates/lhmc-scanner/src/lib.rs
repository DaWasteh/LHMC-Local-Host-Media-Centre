pub mod probe;
pub mod watcher;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use lhmc_db::{
    now_unix_ms, Database, DbError, ExternalSubtitleInput, ScanRunRecord,
    StorageSource, UpsertFileOutcome, UpsertScannedFileInput,
};
use lhmc_hash::{compute_header_hash, compute_quick_hash};
use lhmc_metadata::{epub, nfo};
use lhmc_parser::{
    classify_artwork, classify_file_asset, ext_lower, is_photo_companion_preview,
    parse_media_path, parse_subtitle_for_video, resolve_photo_album_dir, ArtworkKind,
    FileAssetClass, LibraryHint, MediaKind,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{debug, info, warn};
use walkdir::{DirEntry, WalkDir};

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "@eadir",
    "#recycle",
    "$recycle.bin",
    "system volume information",
    ".trash",
    ".trashes",
    ".spotlight-v100",
    ".fseventsd",
    "__macosx",
    "node_modules",
];

#[derive(Debug, Clone)]
pub struct ScannerConfig {
    pub ffprobe_enabled: bool,
    pub ignore_samples: bool,
    /// Extract basic OPF metadata (title/author/year) from `.epub` files during scan.
    pub parse_epub_metadata: bool,
}

impl Default for ScannerConfig {
    fn default() -> Self {
        Self {
            ffprobe_enabled: false,
            ignore_samples: true,
            parse_epub_metadata: true,
        }
    }
}

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSourceScanProgress {
    pub source_id: String,
    pub source_name: String,
    pub phase: String,
    pub files_total: i64,
    pub files_processed: i64,
    pub files_added: i64,
    pub started_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceScanReport {
    pub scan_run_id: String,
    pub source_id: String,
    pub source_name: String,
    pub root_path: String,
    pub status: String,
    pub is_hdd_sequential: bool,
    pub files_scanned: i64,
    pub files_added: i64,
    pub files_updated: i64,
    pub files_moved: i64,
    pub files_unchanged: i64,
    pub raw_jpeg_pairs_collapsed: i64,
    pub files_marked_offline: i64,
    pub duration_ms: i64,
    pub error_message: Option<String>,
}

pub struct MediaScanner {
    db: Database,
    config: ScannerConfig,
    /// Per-drive locks so DIFFERENT HDDs (D:, E:, F:, G:) scan concurrently while sources on
    /// the SAME spinning HDD (e.g. `D:\Filme` and `D:\Film-serie`) never thrash the disk head!
    drive_locks: Mutex<HashMap<String, std::sync::Arc<Mutex<()>>>>,
    /// Live per-source progress snapshots for the UI status bar.
    active_scans: Mutex<HashMap<String, LiveSourceScanProgress>>,
}

impl MediaScanner {
    pub fn new(db: Database, config: ScannerConfig) -> Self {
        Self {
            db,
            config,
            drive_locks: Mutex::new(HashMap::new()),
            active_scans: Mutex::new(HashMap::new()),
        }
    }

    pub fn active_scans(&self) -> Vec<LiveSourceScanProgress> {
        self.active_scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }

    fn update_live_progress(&self, prog: LiveSourceScanProgress) {
        self.active_scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(prog.source_id.clone(), prog);
    }

    fn clear_live_progress(&self, source_id: &str) {
        self.active_scans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(source_id);
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    /// Zero-HDD-read re-parse of all existing Movie/Series/Anime entries in SQLite:
    /// re-runs the latest parser rules on stored paths, collapses split episodes into unified
    /// Series/Anime cards, re-links watch progress, and deletes empty orphan cards!
    pub fn reparse_video_library(&self) -> Result<lhmc_db::ReparseReport, ScanError> {
        let started_ms = now_unix_ms();
        let rows = self.db.list_video_files_for_reparse()?;
        let files_checked = rows.len() as i64;
        let mut files_regrouped = 0i64;

        for row in rows {
            let root = PathBuf::from(&row.source_root_path);
            let path = PathBuf::from(&row.absolute_path);
            let hint = LibraryHint::from_str_lossy(&row.source_library_type);
            let parsed = parse_media_path(&root, &path, hint);

            let needs_episode = parsed.season.is_some() && parsed.episode.is_some();
            let changed = parsed.canonical_key != row.current_canonical_key
                || (needs_episode && row.current_episode_id.is_none());

            if changed {
                self.db.reassign_file_grouping(
                    &row.file_id,
                    &row.content_hash,
                    parsed.kind.as_str(),
                    &parsed.canonical_key,
                    &parsed.title,
                    &parsed.sort_title,
                    parsed.collection_name.as_deref(),
                    &parsed.genres,
                    parsed.folder_watched_hint,
                    parsed.year.map(i64::from),
                    parsed.season.map(i64::from),
                    parsed.episode.map(i64::from),
                    parsed.episode_end.map(i64::from),
                    parsed.episode_sub.map(i64::from),
                    parsed.absolute_episode.map(i64::from),
                    parsed.special_tag.as_deref(),
                    parsed.episode_title.as_deref(),
                    parsed.track_number.map(i64::from),
                )?;
                files_regrouped += 1;
            }
        }

        let orphan_items_removed = self.db.cleanup_orphaned_media()?;
        let duration_ms = now_unix_ms() - started_ms;
        info!(
            checked = files_checked,
            regrouped = files_regrouped,
            orphans_removed = orphan_items_removed,
            duration_ms = duration_ms,
            "Completed zero-HDD video library reparse & grouping cleanup"
        );

        Ok(lhmc_db::ReparseReport {
            files_checked,
            files_regrouped,
            orphan_items_removed,
            duration_ms,
        })
    }

    fn lock_for_drive(&self, root_path: &str) -> std::sync::Arc<Mutex<()>> {
        let key = physical_drive_key(root_path);
        let mut map = self.drive_locks.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(key)
            .or_insert_with(|| std::sync::Arc::new(Mutex::new(())))
            .clone()
    }

    /// Scans all storage sources with **HDD-aware scheduling**:
    /// - Sources on DIFFERENT physical drives (e.g. `D:`, `E:`, `F:`, `G:`) scan concurrently.
    /// - Sources sharing the SAME physical drive (e.g. `D:\Filme` + `D:\Film-serie`) run strictly
    ///   one after another to prevent mechanical seek thrashing!
    pub fn scan_all_sources(&self, trigger: &str) -> Result<Vec<SourceScanReport>, ScanError> {
        let sources = self.db.list_storage_sources()?;
        let mut by_drive: BTreeMap<String, Vec<StorageSource>> = BTreeMap::new();
        for src in sources {
            by_drive
                .entry(physical_drive_key(&src.root_path))
                .or_default()
                .push(src);
        }

        let groups: Vec<Vec<StorageSource>> = by_drive.into_values().collect();
        let reports: Vec<SourceScanReport> = groups
            .into_par_iter()
            .flat_map(|drive_sources| {
                let mut local_reports = Vec::with_capacity(drive_sources.len());
                for src in drive_sources {
                    match self.scan_source(&src.id, trigger) {
                        Ok(rep) => local_reports.push(rep),
                        Err(e) => {
                            warn!(source = %src.name, error = %e, "Failed scanning storage source");
                            local_reports.push(SourceScanReport {
                                scan_run_id: String::new(),
                                source_id: src.id,
                                source_name: src.name,
                                root_path: src.root_path,
                                status: "failed".into(),
                                is_hdd_sequential: src.is_hdd,
                                files_scanned: 0,
                                files_added: 0,
                                files_updated: 0,
                                files_moved: 0,
                                files_unchanged: 0,
                                raw_jpeg_pairs_collapsed: 0,
                                files_marked_offline: 0,
                                duration_ms: 0,
                                error_message: Some(e.to_string()),
                            });
                        }
                    }
                }
                local_reports
            })
            .collect();

        Ok(reports)
    }

    pub fn scan_source(&self, source_id: &str, trigger: &str) -> Result<SourceScanReport, ScanError> {
        let source = self.db.get_storage_source(source_id)?;
        let drive_lock = self.lock_for_drive(&source.root_path);
        let _drive_guard = drive_lock.lock().unwrap_or_else(|e| e.into_inner());

        let started_ms = now_unix_ms();
        let scan_run_id = format!("scan-{}-{}", started_ms, &source.id[..source.id.len().min(8)]);
        let root = PathBuf::from(&source.root_path);

        let existing_map = self.db.list_source_file_fingerprints(&source.id)?;

        // --------------------------------------------------------------------
        // STEP 1: Drive / Network-Share Online Verification (Offline Tolerance)
        // --------------------------------------------------------------------
        if let Err(offline_reason) =
            check_source_reachability(&source, &root, !existing_map.is_empty())
        {
            let marked = self
                .db
                .mark_source_offline(&source.id, Some(&offline_reason))?;
            let finished_ms = now_unix_ms();
            let _ = self.db.record_scan_run(&ScanRunRecord {
                id: scan_run_id.clone(),
                storage_source_id: Some(source.id.clone()),
                trigger: trigger.to_string(),
                status: "source_offline".into(),
                files_scanned: 0,
                files_added: 0,
                files_updated: 0,
                files_moved: 0,
                files_marked_offline: marked,
                started_at_ms: started_ms,
                finished_at_ms: Some(finished_ms),
                error_message: Some(offline_reason.clone()),
            });
            warn!(
                source = %source.name,
                root = %root.display(),
                marked_offline = marked,
                reason = %offline_reason,
                "Storage source unreachable — marked offline while preserving all ratings & progress"
            );
            return Ok(SourceScanReport {
                scan_run_id,
                source_id: source.id,
                source_name: source.name,
                root_path: source.root_path,
                status: "source_offline".into(),
                is_hdd_sequential: source.is_hdd,
                files_scanned: 0,
                files_added: 0,
                files_updated: 0,
                files_moved: 0,
                files_unchanged: 0,
                raw_jpeg_pairs_collapsed: 0,
                files_marked_offline: marked,
                duration_ms: finished_ms - started_ms,
                error_message: Some(offline_reason),
            });
        }

        self.db.mark_source_scan_started(&source.id)?;
        self.update_live_progress(LiveSourceScanProgress {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            phase: "walking".into(),
            files_total: 0,
            files_processed: 0,
            files_added: 0,
            started_at_ms: started_ms,
        });
        let library_hint = LibraryHint::from_str_lossy(&source.library_type);

        // --------------------------------------------------------------------
        // STEP 2: Single sequential directory walk — collect assets + sidecars
        // --------------------------------------------------------------------
        let mut primary_candidates: Vec<DiscoveredAsset> = Vec::new();
        let mut photo_raws: Vec<DiscoveredAsset> = Vec::new();
        let mut photo_standards: Vec<DiscoveredAsset> = Vec::new();
        let mut dir_subtitles: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        let mut dir_artwork: HashMap<PathBuf, DirArtwork> = HashMap::new();
        let mut dir_nfos: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();

        for entry in WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !is_ignored_dir(e))
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path().to_path_buf();
            let parent = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| root.clone());

            let Some(asset_class) = classify_file_asset(&path) else {
                continue;
            };

            match asset_class {
                FileAssetClass::Subtitle => {
                    dir_subtitles.entry(parent).or_default().push(path);
                }
                FileAssetClass::Nfo => {
                    dir_nfos.entry(parent).or_default().push(path);
                }
                FileAssetClass::Video | FileAssetClass::Audio | FileAssetClass::Book => {
                    if let Some(asset) = build_discovered_asset(&root, &path, &parent, &entry, asset_class) {
                        primary_candidates.push(asset);
                    }
                }
                FileAssetClass::PhotoRaw => {
                    // RAW files (`.CR3`, `.CR2`, `.NEF`, `.ARW`, `.DNG`, ...) are ALWAYS real photos!
                    if let Some(asset) = build_discovered_asset(&root, &path, &parent, &entry, asset_class) {
                        photo_raws.push(asset);
                    }
                }
                FileAssetClass::PhotoStandard => {
                    let in_photo_context = library_hint == LibraryHint::Photo
                        || path_has_photo_ancestor(&root, &path);

                    if in_photo_context {
                        if let Some(asset) =
                            build_discovered_asset(&root, &path, &parent, &entry, asset_class)
                        {
                            photo_standards.push(asset);
                        }
                    } else if let Some(art_kind) = classify_artwork(&path) {
                        record_artwork(&mut dir_artwork, parent, &path, art_kind);
                    }
                }
            }
        }

        // --------------------------------------------------------------------
        // STEP 3: RAW + JPEG Companion Pairing (ZERO JPEG duplicates!)
        // --------------------------------------------------------------------
        // Group companion-eligible standard images (JPG/JPEG/HIF/HEIF) by (album_dir, stem_lower).
        // When a RAW file (`_5I_0677.CR3`) shares the same album + stem with `_5I_0677.JPG`
        // (either side-by-side OR across `RAW/` + `JPG/`/`album-root`), attach the JPEG as
        // `companion_preview_path` on the RAW master and DO NOT index the JPEG as a separate photo!
        let mut companion_lookup: HashMap<(PathBuf, String), Vec<usize>> = HashMap::new();
        for (idx, std_img) in photo_standards.iter().enumerate() {
            if is_photo_companion_preview(&std_img.absolute_path) {
                let album_dir = resolve_photo_album_dir(&root, &std_img.absolute_path);
                let stem_key = std_img
                    .absolute_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                companion_lookup
                    .entry((album_dir, stem_key))
                    .or_default()
                    .push(idx);
            }
        }

        let mut consumed_jpeg_indices: HashSet<usize> = HashSet::new();
        let mut raw_jpeg_pairs_collapsed = 0i64;

        for mut raw in photo_raws {
            let album_dir = resolve_photo_album_dir(&root, &raw.absolute_path);
            let stem_key = raw
                .absolute_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();

            if let Some(cand_indices) = companion_lookup.get(&(album_dir, stem_key)) {
                // Prefer exact same directory first, then `.jpg`/`.jpeg` over `.hif`
                let best_idx = cand_indices
                    .iter()
                    .copied()
                    .filter(|i| !consumed_jpeg_indices.contains(i))
                    .min_by_key(|&i| {
                        let c = &photo_standards[i];
                        let same_dir_rank = if c.parent_dir == raw.parent_dir { 0 } else { 1 };
                        let ext = ext_lower(&c.absolute_path).unwrap_or_default();
                        let ext_rank = if matches!(ext.as_str(), "jpg" | "jpeg") { 0 } else { 1 };
                        (same_dir_rank, ext_rank)
                    });

                if let Some(idx) = best_idx {
                    let comp = &photo_standards[idx];
                    raw.companion_preview_path =
                        Some(comp.absolute_path.to_string_lossy().to_string());
                    raw.companion_preview_size = Some(comp.size_bytes);
                    consumed_jpeg_indices.insert(idx);
                    raw_jpeg_pairs_collapsed += 1;
                }
            }
            primary_candidates.push(raw);
        }

        // Only keep standalone photos that were NOT paired as companion previews of a RAW file!
        for (idx, std_img) in photo_standards.into_iter().enumerate() {
            if !consumed_jpeg_indices.contains(&idx) {
                primary_candidates.push(std_img);
            }
        }

        // --------------------------------------------------------------------
        // STEP 4: Delta Filter — skip unchanged files with ZERO disk reads!
        // --------------------------------------------------------------------
        let mut seen_rel_paths: HashSet<String> = HashSet::with_capacity(primary_candidates.len());
        let mut to_process: Vec<DiscoveredAsset> = Vec::new();
        let mut files_unchanged = 0i64;
        let mut files_re_verified = 0i64;

        for asset in primary_candidates {
            seen_rel_paths.insert(asset.relative_path.clone());
            if let Some(prev) = existing_map.get(&asset.relative_path) {
                if prev.size_bytes == asset.size_bytes && prev.mtime_unix == asset.mtime_unix {
                    let companion_changed = prev.companion_preview_path != asset.companion_preview_path
                        || prev.companion_preview_size != asset.companion_preview_size;
                    if companion_changed {
                        let _ = self.db.update_file_companion_preview(
                            &prev.id,
                            asset.companion_preview_path.as_deref(),
                            asset.companion_preview_size,
                        );
                    } else if prev.availability != "online" {
                        let _ = self.db.mark_file_online_verified(&prev.id);
                        files_re_verified += 1;
                    }
                    files_unchanged += 1;
                    continue;
                }
            }
            to_process.push(asset);
        }

        // --------------------------------------------------------------------
        // STEP 5 & 6: Streaming Hashing, Parsing & Incremental DB Persistence
        // (Flushes continuously so items appear live in UI AND survive mid-scan stops!)
        // --------------------------------------------------------------------
        let ignore_samples = self.config.ignore_samples;
        let ffprobe_enabled = self.config.ffprobe_enabled;
        let parse_epub = self.config.parse_epub_metadata;
        let total_to_process = to_process.len() as i64;

        self.update_live_progress(LiveSourceScanProgress {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            phase: "indexing".into(),
            files_total: files_unchanged + total_to_process,
            files_processed: files_unchanged,
            files_added: 0,
            started_at_ms: started_ms,
        });

        let process_one = |asset: DiscoveredAsset| -> Option<PreparedAsset> {
            let mut parsed = parse_media_path(&root, &asset.absolute_path, library_hint);
            if ignore_samples && parsed.is_sample {
                debug!(file = %asset.relative_path, "Skipping sample/trailer file");
                return None;
            }

            let hash_res = match asset.asset_class {
                FileAssetClass::PhotoRaw | FileAssetClass::PhotoStandard => {
                    compute_header_hash(&asset.absolute_path)
                }
                _ => compute_quick_hash(&asset.absolute_path),
            };
            let content_hash = match hash_res {
                Ok(h) => h,
                Err(e) => {
                    warn!(file = %asset.absolute_path.display(), error = %e, "Failed hashing media file");
                    return None;
                }
            };

            let mut overview: Option<String> = None;
            let mut extra_meta_json: Option<String> = None;

            if parse_epub
                && parsed.kind == MediaKind::Book
                && ext_lower(&asset.absolute_path).as_deref() == Some("epub")
            {
                if let Some(meta) = epub::parse_epub(&asset.absolute_path, false) {
                    if let Some(ref t) = meta.title {
                        if !t.trim().is_empty() {
                            parsed.title = t.clone();
                            parsed.sort_title = lhmc_parser::make_sort_title(t);
                        }
                    }
                    if let Some(ref a) = meta.author {
                        if !a.trim().is_empty() {
                            parsed.artist_or_author = Some(a.clone());
                        }
                    }
                    if meta.year.is_some() {
                        parsed.year = meta.year;
                    }
                    overview = meta.description.clone();
                    extra_meta_json = serde_json::to_string(&meta).ok();
                }
            }

            let probed = if ffprobe_enabled
                && matches!(asset.asset_class, FileAssetClass::Video | FileAssetClass::Audio)
            {
                probe::probe_file(&asset.absolute_path)
            } else {
                None
            };

            Some(PreparedAsset {
                asset,
                parsed,
                content_hash,
                overview,
                extra_meta_json,
                probed,
            })
        };

        let mut files_added = 0i64;
        let mut files_updated = 0i64;
        let mut files_moved = 0i64;
        let mut processed_new = 0i64;

        let persist_prepared = |mut item: PreparedAsset,
                                files_added: &mut i64,
                                files_updated: &mut i64,
                                files_moved: &mut i64|
         -> Result<(), ScanError> {
            let video_stem = item
                .asset
                .absolute_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");

            if matches!(
                item.parsed.kind,
                MediaKind::Movie | MediaKind::Series | MediaKind::Anime
            ) {
                if let Some(nfo_list) = dir_nfos.get(&item.asset.parent_dir) {
                    if let Some(nfo_path) = pick_matching_nfo(video_stem, nfo_list) {
                        if let Some(meta) = nfo::parse_nfo_file(nfo_path) {
                            if item.overview.is_none() {
                                item.overview = meta.overview;
                            }
                            if item.parsed.year.is_none() {
                                item.parsed.year = meta.year;
                            }
                            for g in meta.genres {
                                if !item.parsed.genres.iter().any(|x| x.eq_ignore_ascii_case(&g)) {
                                    item.parsed.genres.push(g);
                                }
                            }
                        }
                    }
                }
            }

            let mut matched_subs: Vec<ExternalSubtitleInput> = Vec::new();
            if item.asset.asset_class == FileAssetClass::Video {
                if let Some(sub_paths) = dir_subtitles.get(&item.asset.parent_dir) {
                    for sp in sub_paths {
                        if let Some(psub) = parse_subtitle_for_video(video_stem, sp) {
                            let meta = std::fs::metadata(sp).ok();
                            let size_bytes = meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);
                            let mtime_unix = meta
                                .and_then(|m| m.modified().ok())
                                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            matched_subs.push(ExternalSubtitleInput {
                                relative_path: normalize_relative_path(&root, sp),
                                absolute_path: sp.to_string_lossy().to_string(),
                                format: psub.format,
                                language_code: psub.language_code,
                                title: psub.title,
                                is_forced: psub.is_forced,
                                is_sdh: psub.is_sdh,
                                size_bytes,
                                mtime_unix,
                            });
                        }
                    }
                }
            }

            let (mut poster_path, backdrop_path, logo_path, thumb_path) =
                resolve_artwork(&root, &item.asset.parent_dir, video_stem, &dir_artwork);

            if item.parsed.kind == MediaKind::Photo && poster_path.is_none() {
                poster_path = item.asset.companion_preview_path.clone().or_else(|| {
                    if item.asset.asset_class == FileAssetClass::PhotoStandard {
                        // Never set giant multi-hundred-MB TIFFs as browser album posters directly!
                        let ext = ext_lower(&item.asset.absolute_path).unwrap_or_default();
                        if !matches!(ext.as_str(), "tif" | "tiff") {
                            Some(item.asset.absolute_path.to_string_lossy().to_string())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                });
            }

            let file_name = item
                .asset
                .absolute_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string();
            let extension = ext_lower(&item.asset.absolute_path).unwrap_or_default();

            let upsert_input = UpsertScannedFileInput {
                storage_source_id: source.id.clone(),
                kind: item.parsed.kind.as_str().to_string(),
                canonical_key: item.parsed.canonical_key,
                title: item.parsed.title,
                sort_title: item.parsed.sort_title,
                artist_or_author: item.parsed.artist_or_author,
                collection_name: item.parsed.collection_name,
                genres: item.parsed.genres,
                folder_watched_hint: item.parsed.folder_watched_hint,
                release_year: item.parsed.year.map(i64::from),
                season_number: item.parsed.season.map(i64::from),
                episode_number: item.parsed.episode.map(i64::from),
                episode_end_number: item.parsed.episode_end.map(i64::from),
                episode_sub_number: item.parsed.episode_sub.map(i64::from),
                absolute_number: item.parsed.absolute_episode.map(i64::from),
                special_tag: item.parsed.special_tag,
                episode_title: item.parsed.episode_title,
                relative_path: item.asset.relative_path,
                absolute_path: item.asset.absolute_path.to_string_lossy().to_string(),
                file_name,
                extension,
                size_bytes: item.asset.size_bytes,
                mtime_unix: item.asset.mtime_unix,
                content_hash: item.content_hash,
                media_role: item.parsed.media_role,
                companion_preview_path: item.asset.companion_preview_path,
                companion_preview_size: item.asset.companion_preview_size,
                track_number: item.parsed.track_number.map(i64::from),
                disc_number: item.parsed.disc_number.map(i64::from),
                extra_meta_json: item.extra_meta_json,
                release_group: item.parsed.release_group,
                resolution_label: item.parsed.resolution,
                video_codec_hint: item.parsed.video_codec,
                source_hint: item.parsed.source,
                edition_tag: item.parsed.edition,
                overview: item.overview,
                poster_path,
                backdrop_path,
                logo_path,
                thumb_path,
            };

            let (file_id, outcome) = self.db.upsert_scanned_file(&upsert_input, &matched_subs)?;
            match outcome {
                UpsertFileOutcome::Added => *files_added += 1,
                UpsertFileOutcome::Updated => *files_updated += 1,
                UpsertFileOutcome::Moved => *files_moved += 1,
            }

            if let Some(p) = item.probed {
                let _ = self.db.update_file_probe_metadata(
                    &file_id,
                    p.container_format.as_deref(),
                    p.duration_ms,
                    p.bitrate_bps,
                    p.width,
                    p.height,
                    p.video_codec.as_deref(),
                    p.video_profile.as_deref(),
                    p.video_bit_depth,
                    p.hdr_format.as_deref(),
                    &p.streams_json,
                    &p.chapters_json,
                );
            }
            Ok(())
        };

        // CRITICAL HDD OPTIMIZATION + CRASH-SAFE STREAMING PERSISTENCE:
        // On spinning HDDs (`is_hdd == true`), process strictly sequentially and flush every file
        // immediately into SQLite WAL so progress survives any interruption and appears live in UI!
        if source.is_hdd {
            for asset in to_process {
                if let Some(item) = process_one(asset) {
                    persist_prepared(item, &mut files_added, &mut files_updated, &mut files_moved)?;
                }
                processed_new += 1;
                if processed_new % 25 == 0 || processed_new == total_to_process {
                    self.update_live_progress(LiveSourceScanProgress {
                        source_id: source.id.clone(),
                        source_name: source.name.clone(),
                        phase: "indexing".into(),
                        files_total: files_unchanged + total_to_process,
                        files_processed: files_unchanged + processed_new,
                        files_added,
                        started_at_ms: started_ms,
                    });
                }
            }
        } else {
            // On SSDs, batch in chunks of 64 via Rayon and persist each chunk incrementally.
            let mut remaining = to_process;
            while !remaining.is_empty() {
                let take_n = remaining.len().min(64);
                let chunk: Vec<DiscoveredAsset> = remaining.drain(..take_n).collect();
                let prepared_chunk: Vec<PreparedAsset> =
                    chunk.into_par_iter().filter_map(&process_one).collect();
                for item in prepared_chunk {
                    persist_prepared(item, &mut files_added, &mut files_updated, &mut files_moved)?;
                }
                processed_new += take_n as i64;
                self.update_live_progress(LiveSourceScanProgress {
                    source_id: source.id.clone(),
                    source_name: source.name.clone(),
                    phase: "indexing".into(),
                    files_total: files_unchanged + total_to_process,
                    files_processed: files_unchanged + processed_new,
                    files_added,
                    started_at_ms: started_ms,
                });
            }
        }

        self.clear_live_progress(&source.id);

        // Reuse `existing_map` directly instead of re-querying 48k-120k rows from SQLite!
        let missing_ids: Vec<String> = existing_map
            .values()
            .filter(|fp| !seen_rel_paths.contains(&fp.relative_path) && fp.availability == "online")
            .map(|fp| fp.id.clone())
            .collect();
        let files_marked_offline = self.db.mark_files_missing(&missing_ids)?;

        let needs_flag_refresh =
            (files_added + files_updated + files_moved + files_marked_offline + files_re_verified)
                > 0;
        self.db
            .mark_source_scan_finished(&source.id, None, needs_flag_refresh)?;

        let finished_ms = now_unix_ms();
        let files_scanned = files_unchanged + files_added + files_updated + files_moved;
        let _ = self.db.record_scan_run(&ScanRunRecord {
            id: scan_run_id.clone(),
            storage_source_id: Some(source.id.clone()),
            trigger: trigger.to_string(),
            status: "completed".into(),
            files_scanned,
            files_added,
            files_updated,
            files_moved,
            files_marked_offline,
            started_at_ms: started_ms,
            finished_at_ms: Some(finished_ms),
            error_message: None,
        });

        info!(
            source = %source.name,
            hdd_sequential = source.is_hdd,
            scanned = files_scanned,
            added = files_added,
            updated = files_updated,
            moved = files_moved,
            unchanged = files_unchanged,
            raw_jpg_paired = raw_jpeg_pairs_collapsed,
            missing = files_marked_offline,
            duration_ms = finished_ms - started_ms,
            "Completed storage source scan"
        );

        Ok(SourceScanReport {
            scan_run_id,
            source_id: source.id,
            source_name: source.name,
            root_path: source.root_path,
            status: "completed".into(),
            is_hdd_sequential: source.is_hdd,
            files_scanned,
            files_added,
            files_updated,
            files_moved,
            files_unchanged,
            raw_jpeg_pairs_collapsed,
            files_marked_offline,
            duration_ms: finished_ms - started_ms,
            error_message: None,
        })
    }
}

struct DiscoveredAsset {
    absolute_path: PathBuf,
    relative_path: String,
    parent_dir: PathBuf,
    size_bytes: i64,
    mtime_unix: i64,
    asset_class: FileAssetClass,
    companion_preview_path: Option<String>,
    companion_preview_size: Option<i64>,
}

struct PreparedAsset {
    asset: DiscoveredAsset,
    parsed: lhmc_parser::ParsedMedia,
    content_hash: String,
    overview: Option<String>,
    extra_meta_json: Option<String>,
    probed: Option<probe::ProbedMediaInfo>,
}

#[derive(Default)]
struct DirArtwork {
    poster: Option<String>,
    backdrop: Option<String>,
    logo: Option<String>,
    thumbs: HashMap<String, String>,
}

fn build_discovered_asset(
    root: &Path,
    path: &Path,
    parent: &Path,
    entry: &DirEntry,
    asset_class: FileAssetClass,
) -> Option<DiscoveredAsset> {
    let meta = entry.metadata().ok()?;
    let size_bytes = meta.len() as i64;
    let mtime_unix = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Some(DiscoveredAsset {
        absolute_path: path.to_path_buf(),
        relative_path: normalize_relative_path(root, path),
        parent_dir: parent.to_path_buf(),
        size_bytes,
        mtime_unix,
        asset_class,
        companion_preview_path: None,
        companion_preview_size: None,
    })
}

fn path_has_photo_ancestor(root: &Path, path: &Path) -> bool {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.parent()
        .map(|p| {
            p.components().any(|c| {
                let s = c.as_os_str().to_string_lossy().to_lowercase();
                s == "bilder"
                    || s.starts_with("bilder ")
                    || matches!(s.as_str(), "fotos" | "photos" | "pictures")
            })
        })
        .unwrap_or(false)
}

fn record_artwork(
    map: &mut HashMap<PathBuf, DirArtwork>,
    parent: PathBuf,
    path: &Path,
    art_kind: ArtworkKind,
) {
    let art = map.entry(parent).or_default();
    let p_str = path.to_string_lossy().to_string();
    match art_kind {
        ArtworkKind::Poster if art.poster.is_none() => art.poster = Some(p_str),
        ArtworkKind::Backdrop if art.backdrop.is_none() => art.backdrop = Some(p_str),
        ArtworkKind::Logo if art.logo.is_none() => art.logo = Some(p_str),
        ArtworkKind::Thumb => {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                let base_stem = stem
                    .strip_suffix("-thumb")
                    .unwrap_or(stem)
                    .to_ascii_lowercase();
                art.thumbs.insert(base_stem, p_str);
            }
        }
        _ => {}
    }
}

fn pick_matching_nfo<'a>(video_stem: &str, nfos: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let stem_low = video_stem.to_ascii_lowercase();
    nfos.iter()
        .find(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase() == stem_low)
                .unwrap_or(false)
        })
        .or_else(|| {
            nfos.iter().find(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| matches!(s.to_ascii_lowercase().as_str(), "movie.nfo" | "tvshow.nfo"))
                    .unwrap_or(false)
            })
        })
}

/// Extracts the physical drive key so sources on the SAME HDD serialize while DIFFERENT HDDs run concurrently.
/// - Windows `D:\Filme` & `D:\Film-serie` -> `"D:"`
/// - Windows UNC `\\NAS\Media\Movies` -> `"\\nas\media"`
/// - Unix `/mnt/hdd1/movies` -> `"/mnt/hdd1"`
pub fn physical_drive_key(root_path: &str) -> String {
    let trimmed = root_path.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return format!("{}:", (bytes[0] as char).to_ascii_uppercase());
    }
    if trimmed.starts_with(r"\\") {
        let parts: Vec<&str> = trimmed.trim_start_matches('\\').split('\\').collect();
        if parts.len() >= 2 {
            return format!(r"\\{}\{}", parts[0].to_ascii_lowercase(), parts[1].to_ascii_lowercase());
        }
    }
    let path = Path::new(trimmed);
    let comps: Vec<String> = path
        .components()
        .take(3)
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if comps.is_empty() {
        "default".to_string()
    } else {
        comps.join("/")
    }
}

fn check_source_reachability(
    source: &StorageSource,
    root: &Path,
    had_existing_files: bool,
) -> Result<(), String> {
    if !root.exists() {
        return Err(format!(
            "root path '{}' does not exist (drive/share offline)",
            root.display()
        ));
    }
    if !root.is_dir() {
        return Err(format!("root path '{}' is not a directory", root.display()));
    }
    let mut entries = std::fs::read_dir(root)
        .map_err(|e| format!("cannot read root path '{}': {e}", root.display()))?;

    let is_removable_or_net = matches!(
        source.source_kind.as_str(),
        "removable_usb" | "smb_unc" | "nfs"
    );
    if is_removable_or_net && had_existing_files && entries.next().is_none() {
        return Err(format!(
            "mountpoint '{}' is empty on removable/network source — treating as unmounted/offline",
            root.display()
        ));
    }

    Ok(())
}

fn is_ignored_dir(entry: &DirEntry) -> bool {
    if !entry.file_type().is_dir() {
        return false;
    }
    let Some(name) = entry.file_name().to_str() else {
        return false;
    };
    let low = name.to_ascii_lowercase();
    IGNORED_DIRS.contains(&low.as_str())
}

fn normalize_relative_path(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn resolve_artwork(
    root: &Path,
    parent_dir: &Path,
    video_stem: &str,
    dir_artwork: &HashMap<PathBuf, DirArtwork>,
) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let mut poster = None;
    let mut backdrop = None;
    let mut logo = None;
    let mut thumb = None;

    let stem_low = video_stem.to_ascii_lowercase();
    if let Some(a) = dir_artwork.get(parent_dir) {
        poster = a.poster.clone();
        backdrop = a.backdrop.clone();
        logo = a.logo.clone();
        thumb = a
            .thumbs
            .get(&stem_low)
            .cloned()
            .or_else(|| a.thumbs.get("thumb").cloned());
    }

    if (poster.is_none() || backdrop.is_none() || logo.is_none()) && parent_dir != root {
        if let Some(grandparent) = parent_dir.parent() {
            if grandparent.starts_with(root) {
                if let Some(a) = dir_artwork.get(grandparent) {
                    if poster.is_none() {
                        poster = a.poster.clone();
                    }
                    if backdrop.is_none() {
                        backdrop = a.backdrop.clone();
                    }
                    if logo.is_none() {
                        logo = a.logo.clone();
                    }
                }
            }
        }
    }

    (poster, backdrop, logo, thumb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lhmc_db::{CreateStorageSource, MediaQueryFilter, UserRatingUpsert, WatchProgressUpsert};
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn pairs_camera_raw_and_jpeg_without_duplicate_entries() {
        let db = Database::open_in_memory().unwrap();
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("Camera RAW Photos");

        // Case 1: Side-by-side CR3 + JPG in same folder
        let shoot1 = root.join("2025/01 Januar/25.01.25 Park");
        fs::create_dir_all(&shoot1).unwrap();
        fs::write(shoot1.join("_5I_0001.CR3"), b"raw-bytes-1").unwrap();
        fs::write(shoot1.join("_5I_0001.JPG"), b"jpg-preview-1").unwrap();
        // Standalone JPEG with no RAW -> MUST still appear!
        fs::write(shoot1.join("_5I_0002.JPG"), b"standalone-jpg-2").unwrap();

        // Case 2: Canon workflow with `RAW/` + `JPG/` sibling subfolders inside same shoot
        let shoot2_raw = root.join("2025/02 Februar/10.02.25 Studio/RAW");
        let shoot2_jpg = root.join("2025/02 Februar/10.02.25 Studio/JPG");
        fs::create_dir_all(&shoot2_raw).unwrap();
        fs::create_dir_all(&shoot2_jpg).unwrap();
        fs::write(shoot2_raw.join("_5I_0677.CR3"), b"raw-studio-677").unwrap();
        fs::write(shoot2_jpg.join("_5I_0677.JPG"), b"jpg-studio-677").unwrap();
        // Standalone RAW with no JPEG -> MUST still appear (preview extracted from CR3)!
        fs::write(shoot2_raw.join("_5I_0678.CR3"), b"raw-only-678").unwrap();

        let source = db
            .upsert_storage_source(&CreateStorageSource {
                name: "Camera RAW".into(),
                root_path: root.to_string_lossy().to_string(),
                source_kind: "local_disk".into(),
                library_type: "photo".into(),
                is_hdd: true,
                watch_enabled: false,
            })
            .unwrap();

        let scanner = MediaScanner::new(db.clone(), ScannerConfig::default());
        let rep = scanner.scan_source(&source.id, "manual").unwrap();

        assert_eq!(rep.status, "completed");
        assert!(rep.is_hdd_sequential);
        // 6 files on disk, 2 JPEGs collapsed as companion previews -> ONLY 4 logical photo entries!
        assert_eq!(rep.raw_jpeg_pairs_collapsed, 2);
        assert_eq!(rep.files_added, 4);

        let albums = db
            .query_media(&MediaQueryFilter {
                kind: Some("photo".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(albums.len(), 2);

        let studio = albums.iter().find(|a| a.title == "10.02.25 Studio").unwrap();
        assert_eq!(studio.collection_name.as_deref(), Some("2025 / 02 Februar"));
        let studio_detail = db.get_media_detail(&studio.id).unwrap();
        assert_eq!(studio_detail.files.len(), 2);

        let f677 = studio_detail
            .files
            .iter()
            .find(|f| f.file_name == "_5I_0677.CR3")
            .unwrap();
        assert_eq!(f677.media_role, "raw_master");
        assert!(f677
            .companion_preview_path
            .as_deref()
            .unwrap()
            .ends_with("_5I_0677.JPG"));

        let f678 = studio_detail
            .files
            .iter()
            .find(|f| f.file_name == "_5I_0678.CR3")
            .unwrap();
        assert!(f678.companion_preview_path.is_none());
    }

    #[test]
    fn scans_mixed_movies_series_anime_with_subtitles_and_offline_drive_tolerance() {
        let db = Database::open_in_memory().unwrap();
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("usb_drive");

        let movie_dir = root.join("Movies/Inception (2010)");
        let series_dir = root.join("Serien/Dark (2017)/Season 01");
        let anime_dir = root.join("Anime/Sousou no Frieren");
        fs::create_dir_all(&movie_dir).unwrap();
        fs::create_dir_all(&series_dir).unwrap();
        fs::create_dir_all(&anime_dir).unwrap();

        fs::write(
            movie_dir.join("Inception.2010.2160p.UHD.BluRay.REMUX.HEVC.mkv"),
            b"fake-4k-inception-stream",
        )
        .unwrap();
        fs::write(movie_dir.join("poster.jpg"), b"fake-poster").unwrap();
        fs::write(
            series_dir.join("Dark.S01E01.Geheimnisse.1080p.WEB-DL.mkv"),
            b"fake-dark-ep1",
        )
        .unwrap();
        fs::write(
            anime_dir.join("[SubsPlease] Sousou no Frieren - 01 (1080p) [ABCDEF12].mkv"),
            b"fake-frieren-ep1",
        )
        .unwrap();
        fs::write(
            anime_dir.join("[SubsPlease] Sousou no Frieren - 01 (1080p) [ABCDEF12].de.ass"),
            b"[Script Info]\nTitle: Frieren DE",
        )
        .unwrap();

        let source = db
            .upsert_storage_source(&CreateStorageSource {
                name: "USB Media 8TB".into(),
                root_path: root.to_string_lossy().to_string(),
                source_kind: "removable_usb".into(),
                library_type: "mixed".into(),
                is_hdd: true,
                watch_enabled: false,
            })
            .unwrap();

        let scanner = MediaScanner::new(db.clone(), ScannerConfig::default());
        let rep1 = scanner.scan_source(&source.id, "manual").unwrap();
        assert_eq!(rep1.status, "completed");
        assert_eq!(rep1.files_added, 3);

        let all = db.query_media(&MediaQueryFilter::default()).unwrap();
        assert_eq!(all.len(), 3);
        let anime = all.iter().find(|m| m.kind == "anime").unwrap();
        let anime_detail = db.get_media_detail(&anime.id).unwrap();
        let ep1_hash = anime_detail.seasons[0].episodes[0].files[0].content_hash.clone();

        db.upsert_user_rating(
            &anime.id,
            &UserRatingUpsert {
                score_10: Some(10.0),
                is_favorite: true,
                is_masterpiece: true,
                notes: Some("Absolutes Meisterwerk".into()),
                tags: Some(vec!["Fantasy".into()]),
                member_ratings: None,
            },
        )
        .unwrap();
        db.upsert_watch_progress(&WatchProgressUpsert {
            content_hash: ep1_hash,
            position_ms: 612_000,
            duration_ms: 1_440_000,
            locator: None,
            progress_percent: None,
            completed: None,
            manual_override: false,
            last_audio_stream_idx: Some(1),
            last_sub_stream_idx: Some(2),
            last_external_sub_id: None,
            device_id: Some("livingroom-tv".into()),
            client_updated_at_ms: Some(10_000),
        })
        .unwrap();

        let unplugged = tmp.path().join("usb_drive_unplugged");
        fs::rename(&root, &unplugged).unwrap();

        let rep_offline = scanner.scan_source(&source.id, "manual").unwrap();
        assert_eq!(rep_offline.status, "source_offline");
        assert_eq!(rep_offline.files_marked_offline, 3);

        let detail_offline = db.get_media_detail(&anime.id).unwrap();
        assert!(!detail_offline.item.has_online_files);
        assert_eq!(detail_offline.item.rating.as_ref().unwrap().score_10, Some(10.0));
        assert_eq!(
            detail_offline.seasons[0].episodes[0].progress.as_ref().unwrap().position_ms,
            612_000
        );

        fs::rename(&unplugged, &root).unwrap();
        let rep_online = scanner.scan_source(&source.id, "manual").unwrap();
        assert_eq!(rep_online.status, "completed");
        assert_eq!(rep_online.files_unchanged, 3);
    }
}
