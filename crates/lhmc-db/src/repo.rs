use std::collections::{BTreeMap, HashMap};

use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::franchises::{annotate_franchise_membership, annotate_franchise_membership_conn};
use crate::models::*;
use crate::profiles::{
    enrich_profile_context_batch, filter_summaries_for_kids_conn, load_home_watchlists_conn,
    resolve_profile_id_conn, DEFAULT_PROFILE_ID,
};
use crate::{now_unix_ms, now_unix_secs, Database, DbError, DbResult};

const AUTO_COMPLETE_RATIO: f64 = 0.92;

const MEDIA_SUMMARY_SELECT: &str = "
    SELECT m.id, m.kind, m.canonical_key, m.title, m.original_title, m.sort_title,
           m.artist_or_author, m.collection_name, m.release_year, m.overview, m.genres_json,
           m.poster_path, m.backdrop_path, m.logo_path, m.folder_watched_hint,
           m.has_online_files, m.added_at, m.updated_at,
           (SELECT COUNT(*) FROM media_files f WHERE f.media_item_id = m.id) AS file_count,
           (SELECT COUNT(*) FROM episodes e WHERE e.media_item_id = m.id) AS episode_count,
           (SELECT f.id FROM media_files f WHERE f.media_item_id = m.id
            ORDER BY f.availability ASC, COALESCE(f.disc_number, 0) ASC,
                     COALESCE(f.track_number, 0) ASC, f.relative_path ASC LIMIT 1) AS primary_file_id
    FROM media_items m";

const MEDIA_FILE_SELECT: &str = "
    SELECT id, storage_source_id, media_item_id, episode_id, relative_path, absolute_path,
           file_name, extension, size_bytes, mtime_unix, content_hash, availability,
           media_role, companion_preview_path, companion_preview_size, track_number, disc_number,
           release_group, resolution_label, video_codec_hint, source_hint, edition_tag,
           container_format, duration_ms, bitrate_bps, width, height, video_codec,
           video_profile, video_bit_depth, hdr_format, streams_json, chapters_json,
           extra_meta_json, ffprobe_probed_at
    FROM media_files";

impl Database {
    // ========================================================================
    // STORAGE SOURCES
    // ========================================================================

    pub fn list_storage_sources(&self) -> DbResult<Vec<StorageSource>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, root_path, source_kind, library_type, is_hdd, volume_fingerprint,
                        watch_enabled, is_online, last_seen_online_at, last_scan_started_at,
                        last_scan_finished_at, last_scan_error, created_at, updated_at
                 FROM storage_sources
                 ORDER BY name ASC",
            )?;
            let rows = stmt
                .query_map([], map_storage_source)?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    pub fn get_storage_source(&self, id: &str) -> DbResult<StorageSource> {
        self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT id, name, root_path, source_kind, library_type, is_hdd, volume_fingerprint,
                        watch_enabled, is_online, last_seen_online_at, last_scan_started_at,
                        last_scan_finished_at, last_scan_error, created_at, updated_at
                 FROM storage_sources WHERE id = ?1",
                params![id],
                map_storage_source,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("storage source {id}")))
        })
    }

    pub fn upsert_storage_source(&self, input: &CreateStorageSource) -> DbResult<StorageSource> {
        let trimmed_root = input.root_path.trim();
        if trimmed_root.is_empty() {
            return Err(DbError::Validation("root_path must not be empty".into()));
        }
        let valid_kinds = ["local_disk", "removable_usb", "smb_unc", "nfs", "device_local"];
        if !valid_kinds.contains(&input.source_kind.as_str()) {
            return Err(DbError::Validation(format!(
                "invalid source_kind '{}'",
                input.source_kind
            )));
        }
        validate_storage_root_path(trimmed_root, &input.source_kind)?;
        let valid_types = [
            "mixed",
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
        ];
        if !valid_types.contains(&input.library_type.as_str()) {
            return Err(DbError::Validation(format!(
                "invalid library_type '{}'",
                input.library_type
            )));
        }

        let now = now_unix_secs();
        let id = self.with_conn(|conn| {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT id FROM storage_sources WHERE root_path = ?1",
                    params![trimmed_root],
                    |r| r.get(0),
                )
                .optional()?;

            if let Some(existing_id) = existing {
                conn.execute(
                    "UPDATE storage_sources
                     SET name = ?1, source_kind = ?2, library_type = ?3, is_hdd = ?4,
                         watch_enabled = ?5, updated_at = ?6
                     WHERE id = ?7",
                    params![
                        input.name.trim(),
                        &input.source_kind,
                        &input.library_type,
                        if input.is_hdd { 1 } else { 0 },
                        if input.watch_enabled { 1 } else { 0 },
                        now,
                        &existing_id
                    ],
                )?;
                Ok(existing_id)
            } else {
                let new_id = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO storage_sources (
                        id, name, root_path, source_kind, library_type, is_hdd, watch_enabled,
                        is_online, created_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?8)",
                    params![
                        &new_id,
                        input.name.trim(),
                        trimmed_root,
                        &input.source_kind,
                        &input.library_type,
                        if input.is_hdd { 1 } else { 0 },
                        if input.watch_enabled { 1 } else { 0 },
                        now,
                    ],
                )?;
                Ok(new_id)
            }
        })?;

        self.get_storage_source(&id)
    }

    pub fn delete_storage_source(&self, id: &str) -> DbResult<bool> {
        self.with_conn(|conn| {
            let deleted = conn.execute("DELETE FROM storage_sources WHERE id = ?1", params![id])?;
            if deleted > 0 {
                refresh_all_media_online_flags(conn)?;
            }
            Ok(deleted > 0)
        })
    }

    /// Marks an unreachable/unplugged external drive or NAS share as OFFLINE while preserving
    /// every media item, user rating, preference, and watch progress entry intact.
    pub fn mark_source_offline(&self, source_id: &str, error_msg: Option<&str>) -> DbResult<i64> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "UPDATE storage_sources
                 SET is_online = 0, last_scan_finished_at = ?1, last_scan_error = ?2, updated_at = ?1
                 WHERE id = ?3",
                params![now, error_msg, source_id],
            )?;
            let affected = tx.execute(
                "UPDATE media_files
                 SET availability = 'offline'
                 WHERE storage_source_id = ?1 AND availability = 'online'",
                params![source_id],
            )?;
            refresh_all_media_online_flags(&tx)?;
            tx.commit()?;
            Ok(affected as i64)
        })
    }

    pub fn mark_source_scan_started(&self, source_id: &str) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE storage_sources
                 SET is_online = 1, last_seen_online_at = ?1, last_scan_started_at = ?1,
                     last_scan_error = NULL, updated_at = ?1
                 WHERE id = ?2",
                params![now, source_id],
            )?;
            Ok(())
        })
    }

    pub fn mark_source_scan_finished(
        &self,
        source_id: &str,
        error_msg: Option<&str>,
        refresh_online_flags: bool,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE storage_sources
                 SET last_scan_finished_at = ?1, last_scan_error = ?2, updated_at = ?1
                 WHERE id = ?3",
                params![now, error_msg, source_id],
            )?;
            if refresh_online_flags {
                refresh_all_media_online_flags(conn)?;
            }
            Ok(())
        })
    }

    // ========================================================================
    // SCANNER SUPPORT & DIRECT FILE LOOKUPS
    // ========================================================================

    pub fn list_source_file_fingerprints(
        &self,
        source_id: &str,
    ) -> DbResult<HashMap<String, ExistingFileFingerprint>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, relative_path, size_bytes, mtime_unix, content_hash, availability,
                        companion_preview_path, companion_preview_size
                 FROM media_files WHERE storage_source_id = ?1",
            )?;
            let mut map = HashMap::new();
            let rows = stmt.query_map(params![source_id], |row| {
                Ok(ExistingFileFingerprint {
                    id: row.get(0)?,
                    relative_path: row.get(1)?,
                    size_bytes: row.get(2)?,
                    mtime_unix: row.get(3)?,
                    content_hash: row.get(4)?,
                    availability: row.get(5)?,
                    companion_preview_path: row.get(6)?,
                    companion_preview_size: row.get(7)?,
                })
            })?;
            for r in rows {
                let fp = r?;
                map.insert(fp.relative_path.clone(), fp);
            }
            Ok(map)
        })
    }

    pub fn get_media_file(&self, file_id: &str) -> DbResult<MediaFileRecord> {
        self.with_read_conn(|conn| {
            let sql = format!("{MEDIA_FILE_SELECT} WHERE id = ?1");
            let mut file = conn
                .query_row(&sql, params![file_id], map_media_file_base)
                .optional()?
                .ok_or_else(|| DbError::NotFound(format!("media file {file_id}")))?;
            file.external_subtitles = load_external_subtitles(conn, &file.id)?;
            Ok(file)
        })
    }

    /// Ultra-fast primary-key lookup for `/api/v1/media/{id}/artwork/{kind}` (~0.1 ms, ~980× faster than `get_media_detail`!).
    pub fn get_media_artwork_info(&self, media_id: &str) -> DbResult<MediaArtworkInfo> {
        self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT m.id, m.kind, m.poster_path, m.backdrop_path, m.logo_path, m.updated_at,
                        (SELECT f.id FROM media_files f
                         WHERE f.media_item_id = m.id
                         ORDER BY CASE WHEN f.availability = 'online' THEN 0 ELSE 1 END,
                                  COALESCE(f.disc_number, 0) ASC,
                                  COALESCE(f.track_number, 0) ASC,
                                  f.relative_path ASC
                         LIMIT 1) AS primary_file_id
                 FROM media_items m
                 WHERE m.id = ?1",
                params![media_id],
                |r| {
                    Ok(MediaArtworkInfo {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        poster_path: r.get(2)?,
                        backdrop_path: r.get(3)?,
                        logo_path: r.get(4)?,
                        updated_at: r.get(5)?,
                        primary_file_id: r.get(6)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("media item {media_id}")))
        })
    }

    pub fn get_external_subtitle(&self, sub_id: &str) -> DbResult<ExternalSubtitleRecord> {
        self.with_read_conn(|conn| {
            conn.query_row(
                "SELECT id, media_file_id, relative_path, absolute_path, format,
                        language_code, title, is_forced, is_sdh
                 FROM external_subtitles WHERE id = ?1",
                params![sub_id],
                map_external_subtitle,
            )
            .optional()?
            .ok_or_else(|| DbError::NotFound(format!("external subtitle {sub_id}")))
        })
    }

    pub fn get_progress_by_hash_for_profile(
        &self,
        profile_id: &str,
        content_hash: &str,
    ) -> DbResult<Option<WatchProgressRecord>> {
        self.with_read_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            load_progress_by_hash(conn, &pid, content_hash)
        })
    }

    pub fn get_track_preferences_for_profile(
        &self,
        profile_id: &str,
        media_item_id: &str,
    ) -> DbResult<Option<TrackPreferences>> {
        self.with_read_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            load_track_preferences(conn, &pid, media_item_id)
        })
    }

    pub fn mark_file_online_verified(&self, file_id: &str) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE media_files SET availability = 'online', last_verified_at = ?1 WHERE id = ?2",
                params![now, file_id],
            )?;
            Ok(())
        })
    }

    pub fn update_file_companion_preview(
        &self,
        file_id: &str,
        companion_path: Option<&str>,
        companion_size: Option<i64>,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE media_files
                 SET companion_preview_path = ?1, companion_preview_size = ?2,
                     availability = 'online', last_verified_at = ?3
                 WHERE id = ?4",
                params![companion_path, companion_size, now, file_id],
            )?;
            Ok(())
        })
    }

    pub fn mark_files_missing(&self, file_ids: &[String]) -> DbResult<i64> {
        if file_ids.is_empty() {
            return Ok(0);
        }
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            let mut count = 0i64;
            for id in file_ids {
                count += tx.execute(
                    "UPDATE media_files SET availability = 'missing' WHERE id = ?1 AND availability != 'missing'",
                    params![id],
                )? as i64;
            }
            refresh_all_media_online_flags(&tx)?;
            tx.commit()?;
            Ok(count)
        })
    }

    /// Upserts media item, season, episode, and physical media file in a single atomic transaction.
    /// Automatically detects file renames/moves via `content_hash` and re-links existing `watch_progress`.
    pub fn upsert_scanned_file(
        &self,
        input: &UpsertScannedFileInput,
        subtitles: &[ExternalSubtitleInput],
    ) -> DbResult<(String, UpsertFileOutcome)> {
        let now = now_unix_secs();
        let genres_json = serde_json::to_string(&input.genres).unwrap_or_else(|_| "[]".into());
        let extra_meta = input
            .extra_meta_json
            .as_deref()
            .unwrap_or("{}");

        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;

            // 1. Upsert canonical MediaItem
            let media_item_id: String = if let Some((existing_id, existing_genres_json)) = tx
                .query_row(
                    "SELECT id, genres_json FROM media_items WHERE canonical_key = ?1",
                    params![&input.canonical_key],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?
            {
                let merged_genres = merge_genres_json(&existing_genres_json, &input.genres);
                tx.execute(
                    "UPDATE media_items
                     SET artist_or_author = COALESCE(artist_or_author, ?1),
                         collection_name = COALESCE(collection_name, ?2),
                         release_year = COALESCE(release_year, ?3),
                         overview = COALESCE(overview, ?4),
                         genres_json = ?5,
                         poster_path = COALESCE(poster_path, ?6),
                         backdrop_path = COALESCE(backdrop_path, ?7),
                         logo_path = COALESCE(logo_path, ?8),
                         folder_watched_hint = MAX(folder_watched_hint, ?9),
                         has_online_files = 1,
                         updated_at = ?10
                     WHERE id = ?11",
                    params![
                        &input.artist_or_author,
                        &input.collection_name,
                        input.release_year,
                        &input.overview,
                        &merged_genres,
                        &input.poster_path,
                        &input.backdrop_path,
                        &input.logo_path,
                        if input.folder_watched_hint { 1 } else { 0 },
                        now,
                        &existing_id
                    ],
                )?;
                existing_id
            } else {
                let new_id = Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO media_items (
                        id, kind, canonical_key, title, sort_title, artist_or_author,
                        collection_name, release_year, overview, genres_json,
                        poster_path, backdrop_path, logo_path, folder_watched_hint,
                        has_online_files, added_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 1, ?15, ?15)",
                    params![
                        &new_id,
                        &input.kind,
                        &input.canonical_key,
                        &input.title,
                        &input.sort_title,
                        &input.artist_or_author,
                        &input.collection_name,
                        input.release_year,
                        &input.overview,
                        &genres_json,
                        &input.poster_path,
                        &input.backdrop_path,
                        &input.logo_path,
                        if input.folder_watched_hint { 1 } else { 0 },
                        now
                    ],
                )?;
                new_id
            };

            // 2. Upsert Season + Episode when episodic
            let episode_id: Option<String> = if let (Some(season_num), Some(ep_num)) =
                (input.season_number, input.episode_number)
            {
                let season_id: String = if let Some(sid) = tx
                    .query_row(
                        "SELECT id FROM seasons WHERE media_item_id = ?1 AND season_number = ?2",
                        params![&media_item_id, season_num],
                        |r| r.get(0),
                    )
                    .optional()?
                {
                    sid
                } else {
                    let sid = Uuid::new_v4().to_string();
                    let season_title = if season_num == 0 {
                        "Specials / OVA".to_string()
                    } else {
                        format!("Staffel {season_num}")
                    };
                    tx.execute(
                        "INSERT INTO seasons (id, media_item_id, season_number, title, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                        params![&sid, &media_item_id, season_num, &season_title, now],
                    )?;
                    sid
                };

                let existing_ep: Option<String> = tx
                    .query_row(
                        "SELECT id FROM episodes
                         WHERE media_item_id = ?1
                           AND season_number = ?2
                           AND episode_number = ?3
                           AND COALESCE(episode_sub_number, -1) = COALESCE(?4, -1)
                           AND COALESCE(special_tag, '') = COALESCE(?5, '')",
                        params![
                            &media_item_id,
                            season_num,
                            ep_num,
                            input.episode_sub_number,
                            &input.special_tag
                        ],
                        |r| r.get(0),
                    )
                    .optional()?;

                let eid = if let Some(eid) = existing_ep {
                    tx.execute(
                        "UPDATE episodes
                         SET title = COALESCE(title, ?1),
                             thumb_path = COALESCE(thumb_path, ?2),
                             episode_end_number = COALESCE(episode_end_number, ?3),
                             absolute_number = COALESCE(absolute_number, ?4),
                             updated_at = ?5
                         WHERE id = ?6",
                        params![
                            &input.episode_title,
                            &input.thumb_path,
                            input.episode_end_number,
                            input.absolute_number,
                            now,
                            &eid
                        ],
                    )?;
                    eid
                } else {
                    let eid = Uuid::new_v4().to_string();
                    tx.execute(
                        "INSERT INTO episodes (
                            id, media_item_id, season_id, season_number, episode_number,
                            episode_end_number, episode_sub_number, absolute_number,
                            special_tag, title, thumb_path, created_at, updated_at
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
                        params![
                            &eid,
                            &media_item_id,
                            &season_id,
                            season_num,
                            ep_num,
                            input.episode_end_number,
                            input.episode_sub_number,
                            input.absolute_number,
                            &input.special_tag,
                            &input.episode_title,
                            &input.thumb_path,
                            now
                        ],
                    )?;
                    eid
                };
                Some(eid)
            } else {
                None
            };

            // 3. Upsert MediaFile (check by path first, then check for moved/missing file with same content_hash)
            let existing_by_path: Option<String> = tx
                .query_row(
                    "SELECT id FROM media_files WHERE storage_source_id = ?1 AND relative_path = ?2",
                    params![&input.storage_source_id, &input.relative_path],
                    |r| r.get(0),
                )
                .optional()?;

            let (file_id, outcome) = if let Some(fid) = existing_by_path {
                tx.execute(
                    "UPDATE media_files
                     SET media_item_id = ?1, episode_id = ?2, absolute_path = ?3, file_name = ?4,
                         extension = ?5, size_bytes = ?6, mtime_unix = ?7, content_hash = ?8,
                         availability = 'online', media_role = ?9, companion_preview_path = ?10,
                         companion_preview_size = ?11, track_number = ?12, disc_number = ?13,
                         extra_meta_json = ?14, release_group = ?15, resolution_label = ?16,
                         video_codec_hint = ?17, source_hint = ?18, edition_tag = ?19, last_verified_at = ?20
                     WHERE id = ?21",
                    params![
                        &media_item_id,
                        &episode_id,
                        &input.absolute_path,
                        &input.file_name,
                        &input.extension,
                        input.size_bytes,
                        input.mtime_unix,
                        &input.content_hash,
                        &input.media_role,
                        &input.companion_preview_path,
                        input.companion_preview_size,
                        input.track_number,
                        input.disc_number,
                        extra_meta,
                        &input.release_group,
                        &input.resolution_label,
                        &input.video_codec_hint,
                        &input.source_hint,
                        &input.edition_tag,
                        now,
                        &fid
                    ],
                )?;
                (fid, UpsertFileOutcome::Updated)
            } else {
                let moved_id: Option<String> = tx
                    .query_row(
                        "SELECT id FROM media_files
                         WHERE storage_source_id = ?1 AND content_hash = ?2 AND availability != 'online'
                         LIMIT 1",
                        params![&input.storage_source_id, &input.content_hash],
                        |r| r.get(0),
                    )
                    .optional()?;

                if let Some(fid) = moved_id {
                    tx.execute(
                        "UPDATE media_files
                         SET media_item_id = ?1, episode_id = ?2, relative_path = ?3, absolute_path = ?4,
                             file_name = ?5, extension = ?6, size_bytes = ?7, mtime_unix = ?8,
                             availability = 'online', media_role = ?9, companion_preview_path = ?10,
                             companion_preview_size = ?11, track_number = ?12, disc_number = ?13,
                             extra_meta_json = ?14, release_group = ?15, resolution_label = ?16,
                             video_codec_hint = ?17, source_hint = ?18, edition_tag = ?19, last_verified_at = ?20
                         WHERE id = ?21",
                        params![
                            &media_item_id,
                            &episode_id,
                            &input.relative_path,
                            &input.absolute_path,
                            &input.file_name,
                            &input.extension,
                            input.size_bytes,
                            input.mtime_unix,
                            &input.media_role,
                            &input.companion_preview_path,
                            input.companion_preview_size,
                            input.track_number,
                            input.disc_number,
                            extra_meta,
                            &input.release_group,
                            &input.resolution_label,
                            &input.video_codec_hint,
                            &input.source_hint,
                            &input.edition_tag,
                            now,
                            &fid
                        ],
                    )?;
                    (fid, UpsertFileOutcome::Moved)
                } else {
                    let fid = Uuid::new_v4().to_string();
                    tx.execute(
                        "INSERT INTO media_files (
                            id, storage_source_id, media_item_id, episode_id, relative_path, absolute_path,
                            file_name, extension, size_bytes, mtime_unix, content_hash, availability,
                            media_role, companion_preview_path, companion_preview_size, track_number, disc_number,
                            extra_meta_json, release_group, resolution_label, video_codec_hint, source_hint,
                            edition_tag, first_seen_at, last_verified_at
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'online', ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?23)",
                        params![
                            &fid,
                            &input.storage_source_id,
                            &media_item_id,
                            &episode_id,
                            &input.relative_path,
                            &input.absolute_path,
                            &input.file_name,
                            &input.extension,
                            input.size_bytes,
                            input.mtime_unix,
                            &input.content_hash,
                            &input.media_role,
                            &input.companion_preview_path,
                            input.companion_preview_size,
                            input.track_number,
                            input.disc_number,
                            extra_meta,
                            &input.release_group,
                            &input.resolution_label,
                            &input.video_codec_hint,
                            &input.source_hint,
                            &input.edition_tag,
                            now
                        ],
                    )?;
                    (fid, UpsertFileOutcome::Added)
                }
            };

            // 4. Sync external sidecar subtitles
            tx.execute(
                "DELETE FROM external_subtitles WHERE media_file_id = ?1",
                params![&file_id],
            )?;
            for sub in subtitles {
                tx.execute(
                    "INSERT INTO external_subtitles (
                        id, media_file_id, relative_path, absolute_path, format,
                        language_code, title, is_forced, is_sdh, size_bytes, mtime_unix
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        Uuid::new_v4().to_string(),
                        &file_id,
                        &sub.relative_path,
                        &sub.absolute_path,
                        &sub.format,
                        &sub.language_code,
                        &sub.title,
                        if sub.is_forced { 1 } else { 0 },
                        if sub.is_sdh { 1 } else { 0 },
                        sub.size_bytes,
                        sub.mtime_unix
                    ],
                )?;
            }

            // 5. Re-link any pre-existing watch_progress recorded for this content_hash
            tx.execute(
                "UPDATE watch_progress
                 SET media_item_id = ?1, episode_id = ?2
                 WHERE content_hash = ?3",
                params![&media_item_id, &episode_id, &input.content_hash],
            )?;

            tx.commit()?;
            Ok((file_id, outcome))
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_file_probe_metadata(
        &self,
        file_id: &str,
        container_format: Option<&str>,
        duration_ms: Option<i64>,
        bitrate_bps: Option<i64>,
        width: Option<i64>,
        height: Option<i64>,
        video_codec: Option<&str>,
        video_profile: Option<&str>,
        video_bit_depth: Option<i64>,
        hdr_format: Option<&str>,
        streams_json: &str,
        chapters_json: &str,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE media_files
                 SET container_format = ?1, duration_ms = ?2, bitrate_bps = ?3,
                     width = ?4, height = ?5, video_codec = ?6, video_profile = ?7,
                     video_bit_depth = ?8, hdr_format = ?9, streams_json = ?10,
                     chapters_json = ?11, ffprobe_probed_at = ?12
                 WHERE id = ?13",
                params![
                    container_format,
                    duration_ms,
                    bitrate_bps,
                    width,
                    height,
                    video_codec,
                    video_profile,
                    video_bit_depth,
                    hdr_format,
                    streams_json,
                    chapters_json,
                    now,
                    file_id
                ],
            )?;
            if let Some(dur) = duration_ms {
                conn.execute(
                    "UPDATE episodes SET runtime_ms = COALESCE(runtime_ms, ?1)
                     WHERE id = (SELECT episode_id FROM media_files WHERE id = ?2)",
                    params![dur, file_id],
                )?;
            }
            Ok(())
        })
    }

    pub fn list_video_files_for_reparse(&self) -> DbResult<Vec<ReparseFileRow>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT f.id, f.storage_source_id, s.root_path, s.library_type,
                        f.absolute_path, f.content_hash, f.media_item_id, m.canonical_key, f.episode_id
                 FROM media_files f
                 JOIN storage_sources s ON s.id = f.storage_source_id
                 JOIN media_items m ON m.id = f.media_item_id
                 WHERE m.kind IN ('movie', 'series', 'anime', 'home_video', 'music', 'audio')",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(ReparseFileRow {
                        file_id: r.get(0)?,
                        storage_source_id: r.get(1)?,
                        source_root_path: r.get(2)?,
                        source_library_type: r.get(3)?,
                        absolute_path: r.get(4)?,
                        content_hash: r.get(5)?,
                        current_media_item_id: r.get(6)?,
                        current_canonical_key: r.get(7)?,
                        current_episode_id: r.get(8)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Reassigns an existing `media_file` to its newly parsed canonical item/season/episode
    /// without touching the physical file on disk.
    #[allow(clippy::too_many_arguments)]
    pub fn reassign_file_grouping(
        &self,
        file_id: &str,
        content_hash: &str,
        kind: &str,
        canonical_key: &str,
        title: &str,
        sort_title: &str,
        collection_name: Option<&str>,
        genres: &[String],
        folder_watched_hint: bool,
        release_year: Option<i64>,
        season_number: Option<i64>,
        episode_number: Option<i64>,
        episode_end_number: Option<i64>,
        episode_sub_number: Option<i64>,
        absolute_number: Option<i64>,
        special_tag: Option<&str>,
        episode_title: Option<&str>,
        track_number: Option<i64>,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        let genres_json = serde_json::to_string(genres).unwrap_or_else(|_| "[]".into());
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;

            let media_item_id: String = if let Some((existing_id, existing_genres)) = tx
                .query_row(
                    "SELECT id, genres_json FROM media_items WHERE canonical_key = ?1",
                    params![canonical_key],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?
            {
                let merged = merge_genres_json(&existing_genres, genres);
                tx.execute(
                    "UPDATE media_items
                     SET collection_name = COALESCE(collection_name, ?1),
                         release_year = COALESCE(release_year, ?2),
                         genres_json = ?3,
                         folder_watched_hint = MAX(folder_watched_hint, ?4),
                         updated_at = ?5
                     WHERE id = ?6",
                    params![
                        collection_name,
                        release_year,
                        &merged,
                        if folder_watched_hint { 1 } else { 0 },
                        now,
                        &existing_id
                    ],
                )?;
                existing_id
            } else {
                let new_id = Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO media_items (
                        id, kind, canonical_key, title, sort_title, collection_name,
                        release_year, genres_json, folder_watched_hint, has_online_files,
                        added_at, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, ?10)",
                    params![
                        &new_id,
                        kind,
                        canonical_key,
                        title,
                        sort_title,
                        collection_name,
                        release_year,
                        &genres_json,
                        if folder_watched_hint { 1 } else { 0 },
                        now
                    ],
                )?;
                new_id
            };

            let episode_id: Option<String> = if let (Some(snum), Some(epnum)) =
                (season_number, episode_number)
            {
                let season_id: String = if let Some(sid) = tx
                    .query_row(
                        "SELECT id FROM seasons WHERE media_item_id = ?1 AND season_number = ?2",
                        params![&media_item_id, snum],
                        |r| r.get(0),
                    )
                    .optional()?
                {
                    sid
                } else {
                    let sid = Uuid::new_v4().to_string();
                    let stitle = if snum == 0 {
                        "Specials / OVA".to_string()
                    } else {
                        format!("Staffel {snum}")
                    };
                    tx.execute(
                        "INSERT INTO seasons (id, media_item_id, season_number, title, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                        params![&sid, &media_item_id, snum, &stitle, now],
                    )?;
                    sid
                };

                let eid: String = if let Some(existing_ep) = tx
                    .query_row(
                        "SELECT id FROM episodes
                         WHERE media_item_id = ?1
                           AND season_number = ?2
                           AND episode_number = ?3
                           AND COALESCE(episode_sub_number, -1) = COALESCE(?4, -1)
                           AND COALESCE(special_tag, '') = COALESCE(?5, '')",
                        params![&media_item_id, snum, epnum, episode_sub_number, special_tag],
                        |r| r.get(0),
                    )
                    .optional()?
                {
                    existing_ep
                } else {
                    let eid = Uuid::new_v4().to_string();
                    tx.execute(
                        "INSERT INTO episodes (
                            id, media_item_id, season_id, season_number, episode_number,
                            episode_end_number, episode_sub_number, absolute_number,
                            special_tag, title, created_at, updated_at
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
                        params![
                            &eid,
                            &media_item_id,
                            &season_id,
                            snum,
                            epnum,
                            episode_end_number,
                            episode_sub_number,
                            absolute_number,
                            special_tag,
                            episode_title,
                            now
                        ],
                    )?;
                    eid
                };
                Some(eid)
            } else {
                None
            };

            tx.execute(
                "UPDATE media_files SET media_item_id = ?1, episode_id = ?2, track_number = COALESCE(?3, track_number) WHERE id = ?4",
                params![&media_item_id, &episode_id, track_number, file_id],
            )?;
            tx.execute(
                "UPDATE watch_progress SET media_item_id = ?1, episode_id = ?2 WHERE content_hash = ?3",
                params![&media_item_id, &episode_id, content_hash],
            )?;

            tx.commit()?;
            Ok(())
        })
    }

    /// Removes empty orphaned episodes, seasons, and media_items left behind after re-grouping.
    pub fn cleanup_orphaned_media(&self) -> DbResult<i64> {
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM episodes WHERE id NOT IN (SELECT DISTINCT episode_id FROM media_files WHERE episode_id IS NOT NULL)",
                [],
            )?;
            tx.execute(
                "DELETE FROM seasons WHERE id NOT IN (SELECT DISTINCT season_id FROM episodes)",
                [],
            )?;
            let removed = tx.execute(
                "DELETE FROM media_items WHERE id NOT IN (SELECT DISTINCT media_item_id FROM media_files)",
                [],
            )? as i64;
            refresh_all_media_online_flags(&tx)?;
            tx.commit()?;
            Ok(removed)
        })
    }

    pub fn update_media_item_artwork(
        &self,
        media_item_id: &str,
        poster_path: Option<&str>,
        backdrop_path: Option<&str>,
        logo_path: Option<&str>,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE media_items
                 SET poster_path = COALESCE(?1, poster_path),
                     backdrop_path = COALESCE(?2, backdrop_path),
                     logo_path = COALESCE(?3, logo_path),
                     updated_at = ?4
                 WHERE id = ?5",
                params![poster_path, backdrop_path, logo_path, now, media_item_id],
            )?;
            Ok(())
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_media_item_fetched_metadata(
        &self,
        media_item_id: &str,
        source: &str,
        poster_path: Option<&str>,
        backdrop_path: Option<&str>,
        logo_path: Option<&str>,
        overview: Option<&str>,
        release_year: Option<i64>,
        genres: &[String],
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let existing_genres: String = conn
                .query_row(
                    "SELECT genres_json FROM media_items WHERE id = ?1",
                    params![media_item_id],
                    |r| r.get(0),
                )
                .unwrap_or_else(|_| "[]".into());
            let merged = merge_genres_json(&existing_genres, genres);
            conn.execute(
                "UPDATE media_items
                 SET poster_path = COALESCE(?1, poster_path),
                     backdrop_path = COALESCE(?2, backdrop_path),
                     logo_path = COALESCE(?3, logo_path),
                     overview = COALESCE(?4, overview),
                     release_year = COALESCE(release_year, ?5),
                     genres_json = ?6,
                     metadata_source = ?7,
                     updated_at = ?8
                 WHERE id = ?9",
                params![
                    poster_path,
                    backdrop_path,
                    logo_path,
                    overview,
                    release_year,
                    &merged,
                    source,
                    now,
                    media_item_id
                ],
            )?;
            Ok(())
        })
    }

    pub fn list_media_needing_posters(
        &self,
        kinds: &[String],
        limit: i64,
        force_all: bool,
    ) -> DbResult<Vec<MissingPosterCandidate>> {
        if kinds.is_empty() {
            return Ok(Vec::new());
        }
        self.with_read_conn(|conn| {
            let placeholders = vec!["?"; kinds.len()].join(", ");
            let missing_clause = if force_all {
                ""
            } else {
                "AND (m.poster_path IS NULL OR m.poster_path = '')"
            };
            let sql = format!(
                "SELECT m.id, m.kind, m.title, m.artist_or_author, m.release_year,
                        (SELECT f.absolute_path FROM media_files f
                         WHERE f.media_item_id = m.id
                         ORDER BY CASE WHEN f.availability = 'online' THEN 0 ELSE 1 END,
                                  COALESCE(f.disc_number, 0) ASC,
                                  COALESCE(f.track_number, 0) ASC,
                                  f.relative_path ASC
                         LIMIT 1) AS primary_file_path,
                        (SELECT COUNT(*) FROM episodes e WHERE e.media_item_id = m.id) AS ep_count
                 FROM media_items m
                 WHERE m.kind IN ({placeholders})
                   {missing_clause}
                 ORDER BY CASE m.kind
                            WHEN 'audiobook' THEN 0
                            WHEN 'series' THEN 1
                            WHEN 'anime' THEN 2
                            WHEN 'movie' THEN 3
                            WHEN 'music' THEN 4
                            WHEN 'book' THEN 5
                            ELSE 6
                          END ASC,
                          ep_count DESC,
                          m.sort_title ASC
                 LIMIT ?"
            );
            let mut values: Vec<rusqlite::types::Value> = kinds
                .iter()
                .map(|k| rusqlite::types::Value::Text(k.clone()))
                .collect();
            values.push(rusqlite::types::Value::Integer(limit));

            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(values.iter()), |r| {
                    Ok(MissingPosterCandidate {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        title: r.get(2)?,
                        artist_or_author: r.get(3)?,
                        release_year: r.get(4)?,
                        primary_file_path: r.get(5)?,
                        episode_count: r.get(6)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    pub fn get_artwork_coverage(&self) -> DbResult<Vec<ArtworkKindCoverage>> {
        let gen = self.data_generation();
        if let Ok(guard) = self.caches.read() {
            if let Some((cached_gen, ref rows)) = guard.artwork_coverage {
                if cached_gen == gen {
                    return Ok(rows.clone());
                }
            }
        }
        let rows = self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT kind,
                        COUNT(*) AS total,
                        SUM(CASE WHEN poster_path IS NOT NULL AND poster_path != '' THEN 1 ELSE 0 END) AS with_poster,
                        SUM(CASE WHEN backdrop_path IS NOT NULL AND backdrop_path != '' THEN 1 ELSE 0 END) AS with_backdrop
                 FROM media_items
                 WHERE kind IN ('movie', 'series', 'anime', 'music', 'book', 'audiobook')
                 GROUP BY kind
                 ORDER BY CASE kind
                            WHEN 'movie' THEN 0
                            WHEN 'series' THEN 1
                            WHEN 'anime' THEN 2
                            WHEN 'music' THEN 3
                            WHEN 'book' THEN 4
                            WHEN 'audiobook' THEN 5
                            ELSE 6
                          END ASC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok(ArtworkKindCoverage {
                        kind: r.get(0)?,
                        total: r.get(1)?,
                        with_poster: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        with_backdrop: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })?;
        if let Ok(mut guard) = self.caches.write() {
            guard.artwork_coverage = Some((gen, rows.clone()));
        }
        Ok(rows)
    }

    /// Atomically refreshes `size_bytes`, `mtime_unix`, and `content_hash` in SQLite immediately
    /// after embedding cover art into an audio file (`mp3`/`flac`/`m4a`/`m4b`), migrating any
    /// existing `watch_progress` record so listening progress is never lost.
    pub fn update_file_after_tag_write(
        &self,
        file_id: &str,
        old_hash: &str,
        new_hash: &str,
        new_size: i64,
        new_mtime: i64,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "UPDATE media_files
                 SET size_bytes = ?1,
                     mtime_unix = ?2,
                     content_hash = ?3,
                     last_verified_at = ?4
                 WHERE id = ?5",
                params![new_size, new_mtime, new_hash, now, file_id],
            )?;
            if old_hash != new_hash {
                tx.execute(
                    "UPDATE OR IGNORE watch_progress SET content_hash = ?1 WHERE content_hash = ?2",
                    params![new_hash, old_hash],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    // ========================================================================
    // SCAN AUDIT LOG
    // ========================================================================

    pub fn record_scan_run(&self, run: &ScanRunRecord) -> DbResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO scan_runs (
                    id, storage_source_id, trigger, status, files_scanned, files_added,
                    files_updated, files_moved, files_marked_offline, started_at_ms,
                    finished_at_ms, error_message
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    &run.id,
                    &run.storage_source_id,
                    &run.trigger,
                    &run.status,
                    run.files_scanned,
                    run.files_added,
                    run.files_updated,
                    run.files_moved,
                    run.files_marked_offline,
                    run.started_at_ms,
                    run.finished_at_ms,
                    &run.error_message,
                ],
            )?;
            Ok(())
        })
    }

    // ========================================================================
    // MEDIA CATALOG QUERIES & FTS5 SEARCH
    // ========================================================================

    pub fn query_media(&self, filter: &MediaQueryFilter) -> DbResult<Vec<MediaItemSummary>> {
        self.query_media_for_profile(DEFAULT_PROFILE_ID, filter)
    }

    pub fn query_media_for_profile(
        &self,
        profile_id: &str,
        filter: &MediaQueryFilter,
    ) -> DbResult<Vec<MediaItemSummary>> {
        self.with_read_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let is_kids: bool = conn
                .query_row("SELECT is_kids FROM profiles WHERE id = ?1", params![&pid], |r| {
                    Ok(r.get::<_, i64>(0)? != 0)
                })
                .unwrap_or(false);

            let mut sql = format!(
                "{MEDIA_SUMMARY_SELECT}
                 LEFT JOIN user_ratings r ON r.media_item_id = m.id AND r.profile_id = ?
                 WHERE 1=1"
            );

            let mut values: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(pid.clone())];

            if let Some(ref kind) = filter.kind {
                sql.push_str(" AND m.kind = ?");
                values.push(rusqlite::types::Value::Text(kind.clone()));
            }
            if let Some(ref genre) = filter.genre {
                sql.push_str(" AND LOWER(m.genres_json) LIKE ?");
                values.push(rusqlite::types::Value::Text(format!(
                    "%\"{}\"%",
                    genre.to_ascii_lowercase()
                )));
            }
            if let Some(ref collection) = filter.collection {
                sql.push_str(" AND LOWER(COALESCE(m.collection_name, '')) = ?");
                values.push(rusqlite::types::Value::Text(collection.to_ascii_lowercase()));
            }
            if let Some(ref artist) = filter.artist {
                sql.push_str(" AND LOWER(COALESCE(m.artist_or_author, '')) LIKE ?");
                values.push(rusqlite::types::Value::Text(format!(
                    "%{}%",
                    artist.to_ascii_lowercase()
                )));
            }
            if let Some(min_rating) = filter.min_rating {
                sql.push_str(" AND r.score_10 >= ?");
                values.push(rusqlite::types::Value::Real(min_rating));
            }
            if filter.favorite_only.unwrap_or(false) {
                sql.push_str(" AND (r.is_favorite = 1 OR r.is_masterpiece = 1)");
            }
            if !filter.include_offline.unwrap_or(true) {
                sql.push_str(" AND m.has_online_files = 1");
            }
            if let Some(ref q) = filter.q {
                let cleaned = sanitize_fts_query(q);
                if !cleaned.is_empty() {
                    sql.push_str(
                        " AND m.id IN (SELECT media_item_id FROM media_items_fts WHERE media_items_fts MATCH ?)",
                    );
                    values.push(rusqlite::types::Value::Text(cleaned));
                }
            }

            let order_clause = match filter.sort.as_deref() {
                Some("title_desc") => " ORDER BY m.sort_title DESC",
                Some("added_desc") => " ORDER BY m.added_at DESC, m.sort_title ASC",
                Some("year_desc") => " ORDER BY COALESCE(m.release_year, 0) DESC, m.sort_title ASC",
                Some("rating_desc") => {
                    " ORDER BY COALESCE(r.score_10, 0) DESC, COALESCE(r.is_masterpiece, 0) DESC, m.sort_title ASC"
                }
                Some("episodes_desc") => {
                    " ORDER BY episode_count DESC, file_count DESC, m.sort_title ASC"
                }
                Some("genre_asc") => {
                    " ORDER BY CASE WHEN m.genres_json IS NULL OR m.genres_json = '' OR m.genres_json = '[]' THEN 1 ELSE 0 END ASC, LOWER(m.genres_json) ASC, m.sort_title ASC"
                }
                Some("title_asc") => " ORDER BY m.sort_title ASC",
                _ => {
                    if matches!(filter.kind.as_deref(), Some("photo" | "home_video" | "audio")) {
                        " ORDER BY COALESCE(m.release_year, 0) DESC, m.collection_name DESC, m.sort_title DESC"
                    } else if filter.kind.is_some() {
                        " ORDER BY m.sort_title ASC"
                    } else {
                        " ORDER BY m.added_at DESC, m.sort_title ASC"
                    }
                }
            };
            sql.push_str(order_clause);

            let req_limit = filter.limit.unwrap_or(500).clamp(1, 50_000);
            let req_offset = filter.offset.unwrap_or(0).max(0);
            // For Kids profiles, fetch wider slice before applying parent allowlist/genre rules so pages stay full!
            let sql_limit = if is_kids { 50_000 } else { req_limit };
            let sql_offset = if is_kids { 0 } else { req_offset };
            sql.push_str(" LIMIT ? OFFSET ?");
            values.push(rusqlite::types::Value::Integer(sql_limit));
            values.push(rusqlite::types::Value::Integer(sql_offset));

            let mut stmt = conn.prepare(&sql)?;
            let mut items = stmt
                .query_map(rusqlite::params_from_iter(values.iter()), map_media_summary_base)?
                .collect::<Result<Vec<_>, _>>()?;

            if is_kids {
                items = filter_summaries_for_kids_conn(conn, &pid, items)?;
                let start = (req_offset as usize).min(items.len());
                let end = (start + req_limit as usize).min(items.len());
                items = items[start..end].to_vec();
            }

            enrich_profile_context_batch(conn, &pid, &mut items)?;
            annotate_franchise_membership(self, conn, &mut items)?;
            Ok(items)
        })
    }

    pub fn get_media_detail(&self, media_id: &str) -> DbResult<MediaItemDetail> {
        self.get_media_detail_for_profile(DEFAULT_PROFILE_ID, media_id)
    }

    pub fn get_media_detail_for_profile(
        &self,
        profile_id: &str,
        media_id: &str,
    ) -> DbResult<MediaItemDetail> {
        self.with_read_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let sql = format!("{MEDIA_SUMMARY_SELECT} WHERE m.id = ?1");
            let mut item = conn
                .query_row(&sql, params![media_id], map_media_summary_base)
                .optional()?
                .ok_or_else(|| DbError::NotFound(format!("media item {media_id}")))?;

            let mut single = vec![item];
            single = filter_summaries_for_kids_conn(conn, &pid, single)?;
            if single.is_empty() {
                return Err(DbError::NotFound(
                    "Dieser Inhalt ist im Kinder-Modus nicht freigegeben".into(),
                ));
            }
            enrich_profile_context_batch(conn, &pid, &mut single)?;
            annotate_franchise_membership(self, conn, &mut single)?;
            crate::books::annotate_book_series_membership(self, conn, &mut single)?;
            item = single.pop().unwrap();

            let preferences = load_track_preferences(conn, &pid, &item.id)?;

            let mut tag_stmt = conn.prepare(
                "SELECT t.name FROM user_tags t
                 JOIN media_item_tags mt ON mt.tag_id = t.id
                 WHERE mt.profile_id = ?1 AND mt.media_item_id = ?2
                 ORDER BY t.name ASC",
            )?;
            let tags = tag_stmt
                .query_map(params![&pid, &item.id], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;

            let all_files = load_media_files_for_item(conn, &item.id)?;

            let mut files_by_ep: HashMap<String, Vec<MediaFileRecord>> = HashMap::new();
            let mut top_level_files: Vec<MediaFileRecord> = Vec::new();
            for f in all_files {
                if let Some(ref eid) = f.episode_id {
                    files_by_ep.entry(eid.clone()).or_default().push(f);
                } else {
                    top_level_files.push(f);
                }
            }

            let mut season_stmt = conn.prepare(
                "SELECT id, season_number, title, poster_path
                 FROM seasons WHERE media_item_id = ?1 ORDER BY season_number ASC",
            )?;
            let season_rows: Vec<(String, i64, Option<String>, Option<String>)> = season_stmt
                .query_map(params![&item.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut seasons = Vec::with_capacity(season_rows.len());
            for (sid, snum, stitle, sposter) in season_rows {
                let mut ep_stmt = conn.prepare(
                    "SELECT id, season_number, episode_number, episode_end_number,
                            episode_sub_number, absolute_number, special_tag, title, thumb_path, runtime_ms
                     FROM episodes
                     WHERE season_id = ?1
                     ORDER BY episode_number ASC, COALESCE(episode_sub_number, 0) ASC",
                )?;
                let mut episodes = ep_stmt
                    .query_map(params![&sid], |r| {
                        Ok(EpisodeDetail {
                            id: r.get(0)?,
                            season_number: r.get(1)?,
                            episode_number: r.get(2)?,
                            episode_end_number: r.get(3)?,
                            episode_sub_number: r.get(4)?,
                            absolute_number: r.get(5)?,
                            special_tag: r.get(6)?,
                            title: r.get(7)?,
                            thumb_path: r.get(8)?,
                            runtime_ms: r.get(9)?,
                            files: Vec::new(),
                            progress: None,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;

                for ep in &mut episodes {
                    if let Some(ep_files) = files_by_ep.remove(&ep.id) {
                        if let Some(first_file) = ep_files.first() {
                            ep.progress = load_progress_by_hash(conn, &pid, &first_file.content_hash)?;
                        }
                        ep.files = ep_files;
                    }
                }

                seasons.push(SeasonDetail {
                    id: sid,
                    season_number: snum,
                    title: stitle,
                    poster_path: sposter,
                    episodes,
                });
            }

            Ok(MediaItemDetail {
                item,
                preferences,
                tags,
                files: top_level_files,
                seasons,
            })
        })
    }

    /// Fast aggregated library statistics for header counters and storage dashboard (generation-cached!).
    pub fn get_library_stats(&self) -> DbResult<LibraryStats> {
        let gen = self.data_generation();
        if let Ok(guard) = self.caches.read() {
            if let Some((cached_gen, ref stats)) = guard.stats {
                if cached_gen == gen {
                    return Ok(stats.clone());
                }
            }
        }
        let stats = self.with_read_conn(|conn| {
            let mut by_kind = BTreeMap::new();
            let mut stmt = conn.prepare("SELECT kind, COUNT(*) FROM media_items GROUP BY kind")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            let mut total_items = 0i64;
            for r in rows {
                let (k, c) = r?;
                total_items += c;
                by_kind.insert(k, c);
            }

            let (total_files, online_files, offline_files, total_size_bytes, raw_jpeg_paired_count): (
                i64,
                i64,
                i64,
                i64,
                i64,
            ) = conn.query_row(
                "SELECT COUNT(*),
                        SUM(CASE WHEN availability = 'online' THEN 1 ELSE 0 END),
                        SUM(CASE WHEN availability != 'online' THEN 1 ELSE 0 END),
                        COALESCE(SUM(size_bytes), 0),
                        SUM(CASE WHEN companion_preview_path IS NOT NULL THEN 1 ELSE 0 END)
                 FROM media_files",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                        r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        r.get(3)?,
                        r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                    ))
                },
            )?;

            Ok(LibraryStats {
                total_items,
                total_files,
                online_files,
                offline_files,
                total_size_bytes,
                raw_jpeg_paired_count,
                by_kind,
            })
        })?;
        if let Ok(mut guard) = self.caches.write() {
            guard.stats = Some((gen, stats.clone()));
        }
        Ok(stats)
    }

    /// Builds the Netflix-style home screen shelves scoped strictly to `profile_id`
    /// (with linked Duo watchlists, Crunchyroll-style franchises, and Kids Mode filtering!).
    pub fn get_home_shelves_for_profile(&self, profile_id: &str) -> DbResult<HomeShelves> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let active_profile = self.get_profile(&pid)?;

        let continue_watching = self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT wp.content_hash, wp.media_item_id, wp.episode_id, wp.position_ms, wp.duration_ms,
                        wp.locator, wp.progress_percent, wp.completed, wp.play_count, wp.manual_override,
                        wp.last_audio_stream_idx, wp.last_sub_stream_idx, wp.last_external_sub_id,
                        wp.last_device_id, wp.client_updated_at_ms, wp.server_received_at_ms, wp.sync_version,
                        e.season_number, e.episode_number, e.title
                 FROM watch_progress wp
                 JOIN media_items m ON m.id = wp.media_item_id
                 LEFT JOIN episodes e ON e.id = wp.episode_id
                 WHERE wp.profile_id = ?1
                   AND wp.completed = 0
                   AND (wp.position_ms > 0 OR wp.locator IS NOT NULL)
                 ORDER BY wp.client_updated_at_ms DESC
                 LIMIT 24",
            )?;

            type ContinueWatchingRow = (WatchProgressRecord, Option<i64>, Option<i64>, Option<String>);
            let raw_rows: Vec<ContinueWatchingRow> = stmt
                .query_map(params![&pid], |r| {
                    Ok((
                        map_watch_progress(r)?,
                        r.get(17)?,
                        r.get(18)?,
                        r.get(19)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let summary_sql = format!("{MEDIA_SUMMARY_SELECT} WHERE m.id = ?1");
            let mut seen_media = BTreeMap::new();
            let mut summaries = Vec::new();
            let mut meta_rows = Vec::new();
            for (prog, snum, epnum, eptitle) in raw_rows {
                let Some(ref mid) = prog.media_item_id else {
                    continue;
                };
                if seen_media.contains_key(mid) {
                    continue;
                }
                seen_media.insert(mid.clone(), ());

                if let Some(summary) = conn
                    .query_row(&summary_sql, params![mid], map_media_summary_base)
                    .optional()?
                {
                    summaries.push(summary);
                    meta_rows.push((mid.clone(), prog, snum, epnum, eptitle));
                }
            }

            let mut filtered = filter_summaries_for_kids_conn(conn, &pid, summaries)?;
            enrich_profile_context_batch(conn, &pid, &mut filtered)?;
            let mut by_id: HashMap<String, MediaItemSummary> =
                filtered.into_iter().map(|s| (s.id.clone(), s)).collect();

            let mut shelf = Vec::with_capacity(by_id.len());
            for (mid, prog, snum, epnum, eptitle) in meta_rows {
                if let Some(mut enriched) = by_id.remove(&mid) {
                    enriched.latest_progress = Some(prog.clone());
                    shelf.push(ContinueWatchingItem {
                        media: enriched,
                        episode_id: prog.episode_id.clone(),
                        season_number: snum,
                        episode_number: epnum,
                        episode_title: eptitle,
                        progress: prog,
                    });
                }
            }
            Ok(shelf)
        })?;

        let (my_watchlist, linked_watchlists) =
            self.with_read_conn(|conn| load_home_watchlists_conn(conn, &pid))?;

        let mut franchises = self.list_franchises_for_profile(&pid, None)?;
        franchises.truncate(24);

        let recently_added = self.query_media_for_profile(
            &pid,
            &MediaQueryFilter {
                sort: Some("added_desc".into()),
                limit: Some(24),
                ..Default::default()
            },
        )?;

        let top_rated = self.with_read_conn(|conn| {
            // For a Duo/Group profile, pull top rated items rated by its members OR the group itself!
            let sql = if active_profile.is_group {
                format!(
                    "{MEDIA_SUMMARY_SELECT}
                     JOIN user_ratings r ON r.media_item_id = m.id
                     WHERE (r.profile_id = ?1 OR r.profile_id IN (SELECT member_profile_id FROM profile_members WHERE group_profile_id = ?1))
                       AND (r.score_10 IS NOT NULL OR r.is_masterpiece = 1 OR r.is_favorite = 1)
                     GROUP BY m.id
                     ORDER BY AVG(COALESCE(r.score_10, 0)) DESC, MAX(r.is_masterpiece) DESC, MAX(r.is_favorite) DESC
                     LIMIT 24"
                )
            } else {
                format!(
                    "{MEDIA_SUMMARY_SELECT}
                     JOIN user_ratings r ON r.media_item_id = m.id AND r.profile_id = ?1
                     WHERE r.score_10 IS NOT NULL OR r.is_masterpiece = 1 OR r.is_favorite = 1
                     ORDER BY COALESCE(r.score_10, 0) DESC, r.is_masterpiece DESC, r.is_favorite DESC
                     LIMIT 24"
                )
            };
            let mut stmt = conn.prepare(&sql)?;
            let mut items = stmt
                .query_map(params![&pid], map_media_summary_base)?
                .collect::<Result<Vec<_>, _>>()?;
            items = filter_summaries_for_kids_conn(conn, &pid, items)?;
            enrich_profile_context_batch(conn, &pid, &mut items)?;
            annotate_franchise_membership(self, conn, &mut items)?;
            Ok(items)
        })?;

        let by_kind = |k: &str, sort: &str| {
            self.query_media_for_profile(
                &pid,
                &MediaQueryFilter {
                    kind: Some(k.into()),
                    sort: Some(sort.into()),
                    limit: Some(24),
                    ..Default::default()
                },
            )
        };

        Ok(HomeShelves {
            active_profile,
            continue_watching,
            my_watchlist,
            linked_watchlists,
            franchises,
            recently_added,
            top_rated,
            movies: by_kind("movie", "title_asc")?,
            series: by_kind("series", "episodes_desc")?,
            anime: by_kind("anime", "episodes_desc")?,
            music: by_kind("music", "title_asc")?,
            music_videos: by_kind("music_video", "title_asc")?,
            books: by_kind("book", "title_asc")?,
            audiobooks: by_kind("audiobook", "title_asc")?,
            photos: by_kind("photo", "year_desc")?,
            home_videos: by_kind("home_video", "year_desc")?,
            audio_recordings: by_kind("audio", "year_desc")?,
        })
    }

    // ========================================================================
    // CROSS-DEVICE WATCH/READ/LISTEN PROGRESS & OFFLINE SYNC (PER PROFILE!)
    // ========================================================================

    pub fn upsert_watch_progress(&self, input: &WatchProgressUpsert) -> DbResult<WatchProgressRecord> {
        self.upsert_watch_progress_for_profile(DEFAULT_PROFILE_ID, input)
    }

    pub fn upsert_watch_progress_for_profile(
        &self,
        profile_id: &str,
        input: &WatchProgressUpsert,
    ) -> DbResult<WatchProgressRecord> {
        let mut res = self.sync_watch_progress_batch_for_profile(
            profile_id,
            std::slice::from_ref(input),
            None,
        )?;
        if let Some(rec) = res.delta_records.pop() {
            return Ok(rec);
        }
        self.with_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            load_progress_by_hash(conn, &pid, &input.content_hash)?
                .ok_or_else(|| DbError::NotFound(format!("progress {}", input.content_hash)))
        })
    }

    pub fn sync_watch_progress_batch(
        &self,
        updates: &[WatchProgressUpsert],
        since_version: Option<i64>,
    ) -> DbResult<ProgressSyncResult> {
        self.sync_watch_progress_batch_for_profile(DEFAULT_PROFILE_ID, updates, since_version)
    }

    pub fn sync_watch_progress_batch_for_profile(
        &self,
        profile_id: &str,
        updates: &[WatchProgressUpsert],
        since_version: Option<i64>,
    ) -> DbResult<ProgressSyncResult> {
        let now_ms = now_unix_ms();

        self.with_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let tx = conn.unchecked_transaction()?;

            let mut current_ver: i64 = tx.query_row(
                "SELECT COALESCE(MAX(sync_version), 0) FROM watch_progress WHERE profile_id = ?1",
                params![&pid],
                |r| r.get(0),
            )?;

            let mut applied = 0usize;
            let mut skipped_stale = 0usize;

            for upd in updates {
                if upd.content_hash.trim().is_empty() {
                    return Err(DbError::Validation("content_hash must not be empty".into()));
                }
                if upd.position_ms < 0 || upd.duration_ms < 0 {
                    return Err(DbError::Validation("position_ms/duration_ms must be >= 0".into()));
                }

                let client_ts = upd.client_updated_at_ms.unwrap_or(now_ms);
                let pct = upd.progress_percent.or_else(|| {
                    if upd.duration_ms > 0 {
                        Some(((upd.position_ms as f64 / upd.duration_ms as f64) * 100.0).clamp(0.0, 100.0))
                    } else {
                        None
                    }
                });
                let auto_completed = if let Some(p) = pct {
                    (p / 100.0) >= AUTO_COMPLETE_RATIO
                } else {
                    false
                };
                let completed = upd.completed.unwrap_or(auto_completed);

                let existing = load_progress_by_hash(&tx, &pid, &upd.content_hash)?;

                if let Some(ref prev) = existing {
                    let is_stale = client_ts < prev.client_updated_at_ms
                        || (client_ts == prev.client_updated_at_ms
                            && !completed
                            && (prev.completed || upd.position_ms < prev.position_ms));
                    if is_stale {
                        skipped_stale += 1;
                        continue;
                    }
                }

                let (media_item_id, episode_id): (Option<String>, Option<String>) = tx
                    .query_row(
                        "SELECT media_item_id, episode_id FROM media_files WHERE content_hash = ?1 LIMIT 1",
                        params![&upd.content_hash],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .unwrap_or((None, None));

                let prev_play_count = existing.as_ref().map(|e| e.play_count).unwrap_or(0);
                let prev_completed = existing.as_ref().map(|e| e.completed).unwrap_or(false);
                let next_play_count = if completed && !prev_completed {
                    prev_play_count + 1
                } else {
                    prev_play_count
                };

                current_ver += 1;
                tx.execute(
                    "INSERT INTO watch_progress (
                        profile_id, content_hash, media_item_id, episode_id, position_ms, duration_ms,
                        locator, progress_percent, completed, play_count, manual_override,
                        last_audio_stream_idx, last_sub_stream_idx, last_external_sub_id,
                        last_device_id, client_updated_at_ms, server_received_at_ms, sync_version
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
                    ON CONFLICT(profile_id, content_hash) DO UPDATE SET
                        media_item_id = COALESCE(excluded.media_item_id, watch_progress.media_item_id),
                        episode_id = COALESCE(excluded.episode_id, watch_progress.episode_id),
                        position_ms = excluded.position_ms,
                        duration_ms = MAX(excluded.duration_ms, watch_progress.duration_ms),
                        locator = COALESCE(excluded.locator, watch_progress.locator),
                        progress_percent = COALESCE(excluded.progress_percent, watch_progress.progress_percent),
                        completed = excluded.completed,
                        play_count = excluded.play_count,
                        manual_override = excluded.manual_override,
                        last_audio_stream_idx = COALESCE(excluded.last_audio_stream_idx, watch_progress.last_audio_stream_idx),
                        last_sub_stream_idx = COALESCE(excluded.last_sub_stream_idx, watch_progress.last_sub_stream_idx),
                        last_external_sub_id = COALESCE(excluded.last_external_sub_id, watch_progress.last_external_sub_id),
                        last_device_id = COALESCE(excluded.last_device_id, watch_progress.last_device_id),
                        client_updated_at_ms = excluded.client_updated_at_ms,
                        server_received_at_ms = excluded.server_received_at_ms,
                        sync_version = excluded.sync_version",
                    params![
                        &pid,
                        &upd.content_hash,
                        &media_item_id,
                        &episode_id,
                        upd.position_ms,
                        upd.duration_ms,
                        &upd.locator,
                        pct,
                        if completed { 1 } else { 0 },
                        next_play_count,
                        if upd.manual_override { 1 } else { 0 },
                        upd.last_audio_stream_idx,
                        upd.last_sub_stream_idx,
                        &upd.last_external_sub_id,
                        &upd.device_id,
                        client_ts,
                        now_ms,
                        current_ver,
                    ],
                )?;
                applied += 1;
            }

            let delta_records = if let Some(since) = since_version {
                let mut stmt = tx.prepare(
                    "SELECT content_hash, media_item_id, episode_id, position_ms, duration_ms,
                            locator, progress_percent, completed, play_count, manual_override,
                            last_audio_stream_idx, last_sub_stream_idx, last_external_sub_id,
                            last_device_id, client_updated_at_ms, server_received_at_ms, sync_version
                     FROM watch_progress
                     WHERE profile_id = ?1 AND sync_version > ?2
                     ORDER BY sync_version ASC",
                )?;
                let rows = stmt
                    .query_map(params![&pid, since], map_watch_progress)?
                    .collect::<Result<Vec<_>, _>>()?;
                rows
            } else if updates.len() == 1 {
                load_progress_by_hash(&tx, &pid, &updates[0].content_hash)?
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            };

            tx.commit()?;
            Ok(ProgressSyncResult {
                applied,
                skipped_stale,
                current_sync_version: current_ver,
                delta_records,
            })
        })
    }

    /// Removes a media item from the active profile's "Weiterschauen" (Continue Watching) shelf
    /// by deleting unfinished (`completed = 0`) progress rows for that item while preserving
    /// already-completed episodes (`completed = 1`) and other household profiles' progress.
    pub fn clear_continue_watching_for_profile(
        &self,
        profile_id: &str,
        media_item_id: &str,
    ) -> DbResult<usize> {
        self.with_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let affected = conn.execute(
                "DELETE FROM watch_progress
                 WHERE profile_id = ?1
                   AND completed = 0
                   AND (
                       media_item_id = ?2
                       OR content_hash IN (
                           SELECT content_hash FROM media_files WHERE media_item_id = ?2
                       )
                   )",
                params![&pid, media_item_id],
            )?;
            Ok(affected)
        })
    }

    // ========================================================================
    // PERSONAL & MULTI-PERSON CO-WATCH RATINGS, TAGS & TRACK PREFERENCES
    // ========================================================================

    pub fn upsert_user_rating(
        &self,
        media_item_id: &str,
        input: &UserRatingUpsert,
    ) -> DbResult<UserRating> {
        self.upsert_user_rating_for_profile(DEFAULT_PROFILE_ID, media_item_id, input)
    }

    pub fn upsert_user_rating_for_profile(
        &self,
        profile_id: &str,
        media_item_id: &str,
        input: &UserRatingUpsert,
    ) -> DbResult<UserRating> {
        let validate_score = |s: Option<f64>| -> DbResult<()> {
            if let Some(score) = s {
                let valid_range = (1.0..=10.0).contains(&score);
                let is_half_step = ((score * 2.0).round() - score * 2.0).abs() < 1e-9;
                if !valid_range || !is_half_step {
                    return Err(DbError::Validation(
                        "score_10 must be between 1.0 and 10.0 in 0.5 increments".into(),
                    ));
                }
            }
            Ok(())
        };
        validate_score(input.score_10)?;
        if let Some(ref list) = input.member_ratings {
            for mr in list {
                validate_score(mr.score_10)?;
            }
        }

        let now_ms = now_unix_ms();
        self.with_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM media_items WHERE id = ?1)",
                params![media_item_id],
                |r| r.get(0),
            )?;
            if !exists {
                return Err(DbError::NotFound(format!("media item {media_item_id}")));
            }

            let active_is_kids: bool = conn
                .query_row("SELECT is_kids FROM profiles WHERE id = ?1", params![&pid], |r| {
                    Ok(r.get::<_, i64>(0)? != 0)
                })
                .unwrap_or(false);

            let tx = conn.unchecked_transaction()?;

            // 1. Save individual member scores when co-watching (e.g. Rolo & Bärbel OR solo + guest!)
            // Security guard: Kids profiles cannot overwrite ratings of other household profiles!
            let mut computed_group_score = input.score_10;
            let mut computed_fav = input.is_favorite;
            let mut computed_master = input.is_masterpiece;

            if let Some(ref mlist) = input.member_ratings {
                let mut scores = Vec::new();
                for mr in mlist {
                    let target_pid = resolve_profile_id_conn(&tx, Some(&mr.profile_id))?;
                    if active_is_kids && target_pid != pid {
                        return Err(DbError::Validation(
                            "Kinder-Profile dürfen keine fremden Bewertungen überschreiben".into(),
                        ));
                    }
                    tx.execute(
                        "INSERT INTO user_ratings (
                            profile_id, media_item_id, score_10, is_favorite, is_masterpiece, notes, rated_at_ms, updated_at_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
                        ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
                            score_10 = excluded.score_10,
                            is_favorite = excluded.is_favorite,
                            is_masterpiece = excluded.is_masterpiece,
                            notes = COALESCE(excluded.notes, user_ratings.notes),
                            updated_at_ms = excluded.updated_at_ms",
                        params![
                            &target_pid,
                            media_item_id,
                            mr.score_10,
                            if mr.is_favorite { 1 } else { 0 },
                            if mr.is_masterpiece { 1 } else { 0 },
                            &mr.notes,
                            now_ms
                        ],
                    )?;
                    if let Some(sc) = mr.score_10 {
                        scores.push(sc);
                    }
                    computed_fav = computed_fav || mr.is_favorite;
                    computed_master = computed_master || mr.is_masterpiece;
                }
                if computed_group_score.is_none() && !scores.is_empty() {
                    let avg = scores.iter().sum::<f64>() / (scores.len() as f64);
                    computed_group_score = Some((avg * 10.0).round() / 10.0);
                }
            }

            // 2. Also persist rating row for active profile (for Solo profiles or Group aggregate notes)
            let already_written_active = input
                .member_ratings
                .as_ref()
                .map(|l| l.iter().any(|m| m.profile_id == pid))
                .unwrap_or(false);
            if !already_written_active {
                tx.execute(
                    "INSERT INTO user_ratings (
                        profile_id, media_item_id, score_10, is_favorite, is_masterpiece, notes, rated_at_ms, updated_at_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
                    ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
                        score_10 = excluded.score_10,
                        is_favorite = excluded.is_favorite,
                        is_masterpiece = excluded.is_masterpiece,
                        notes = excluded.notes,
                        updated_at_ms = excluded.updated_at_ms",
                    params![
                        &pid,
                        media_item_id,
                        computed_group_score,
                        if computed_fav { 1 } else { 0 },
                        if computed_master { 1 } else { 0 },
                        &input.notes,
                        now_ms
                    ],
                )?;
            }

            if let Some(ref tags) = input.tags {
                tx.execute(
                    "DELETE FROM media_item_tags WHERE profile_id = ?1 AND media_item_id = ?2",
                    params![&pid, media_item_id],
                )?;
                for raw_tag in tags {
                    let tag = raw_tag.trim();
                    if tag.is_empty() {
                        continue;
                    }
                    let tag_id: String = if let Some(tid) = tx
                        .query_row(
                            "SELECT id FROM user_tags WHERE name = ?1 COLLATE NOCASE",
                            params![tag],
                            |r| r.get(0),
                        )
                        .optional()?
                    {
                        tid
                    } else {
                        let tid = Uuid::new_v4().to_string();
                        tx.execute(
                            "INSERT INTO user_tags (id, name) VALUES (?1, ?2)",
                            params![&tid, tag],
                        )?;
                        tid
                    };
                    tx.execute(
                        "INSERT OR IGNORE INTO media_item_tags (profile_id, media_item_id, tag_id) VALUES (?1, ?2, ?3)",
                        params![&pid, media_item_id, &tag_id],
                    )?;
                }
            }

            let rating = load_rating(&tx, &pid, media_item_id)?
                .ok_or_else(|| DbError::NotFound("user rating".into()))?;
            tx.commit()?;
            Ok(rating)
        })
    }

    pub fn upsert_track_preferences_for_profile(
        &self,
        profile_id: &str,
        media_item_id: &str,
        input: &TrackPreferencesUpsert,
    ) -> DbResult<TrackPreferences> {
        let now_ms = now_unix_ms();
        self.with_conn(|conn| {
            let pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM media_items WHERE id = ?1)",
                params![media_item_id],
                |r| r.get(0),
            )?;
            if !exists {
                return Err(DbError::NotFound(format!("media item {media_item_id}")));
            }
            conn.execute(
                "INSERT INTO track_preferences (
                    profile_id, media_item_id, preferred_audio_lang, preferred_audio_title,
                    preferred_sub_lang, preferred_sub_format, subtitles_enabled, updated_at_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
                    preferred_audio_lang = excluded.preferred_audio_lang,
                    preferred_audio_title = excluded.preferred_audio_title,
                    preferred_sub_lang = excluded.preferred_sub_lang,
                    preferred_sub_format = excluded.preferred_sub_format,
                    subtitles_enabled = excluded.subtitles_enabled,
                    updated_at_ms = excluded.updated_at_ms",
                params![
                    &pid,
                    media_item_id,
                    &input.preferred_audio_lang,
                    &input.preferred_audio_title,
                    &input.preferred_sub_lang,
                    &input.preferred_sub_format,
                    if input.subtitles_enabled { 1 } else { 0 },
                    now_ms
                ],
            )?;
            load_track_preferences(conn, &pid, media_item_id)?
                .ok_or_else(|| DbError::NotFound("track preferences".into()))
        })
    }
}

// ============================================================================
// INTERNAL HELPERS & ROW MAPPERS
// ============================================================================

fn merge_genres_json(existing_json: &str, incoming: &[String]) -> String {
    let mut list: Vec<String> = serde_json::from_str(existing_json).unwrap_or_default();
    for g in incoming {
        if !list.iter().any(|e| e.eq_ignore_ascii_case(g)) {
            list.push(g.clone());
        }
    }
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
}

/// Rejects dangerous OS system roots and unintended UNC network paths (which trigger Windows Net-NTLMv2 auth leaks).
fn validate_storage_root_path(root: &str, source_kind: &str) -> DbResult<()> {
    let norm = root.trim().replace('/', "\\");
    let lower = norm.to_ascii_lowercase();

    // Block UNC shares unless the operator explicitly chose `smb_unc`
    let is_unc = norm.starts_with(r"\\") || root.trim().starts_with("//");
    if is_unc && source_kind != "smb_unc" {
        return Err(DbError::Validation(
            "UNC-Netzwerkpfade sind nur mit source_kind='smb_unc' erlaubt".into(),
        ));
    }

    // Block OS system directories from being indexed as media libraries
    const BLOCKED_PREFIXES: &[&str] = &[
        r"c:\windows",
        r"c:\program files",
        r"c:\program files (x86)",
        r"c:\programdata",
        r"c:\system volume information",
        r"\etc",
        r"\proc",
        r"\sys",
        r"\dev",
        r"\boot",
        r"\root",
    ];
    for prefix in BLOCKED_PREFIXES {
        if lower == *prefix
            || lower.starts_with(&format!(r"{prefix}\"))
            || lower.starts_with(&format!(r"{prefix}/"))
        {
            return Err(DbError::Validation(format!(
                "Systemverzeichnis '{root}' darf nicht als Medienquelle eingebunden werden"
            )));
        }
    }
    Ok(())
}

fn refresh_all_media_online_flags(conn: &rusqlite::Connection) -> DbResult<()> {
    // Only rewrite rows whose online flag actually changed (prevents 20,022-row WAL bloat on scans!)
    conn.execute(
        "UPDATE media_items
         SET has_online_files = CASE WHEN EXISTS(
             SELECT 1 FROM media_files f
             WHERE f.media_item_id = media_items.id AND f.availability = 'online'
         ) THEN 1 ELSE 0 END
         WHERE has_online_files != CASE WHEN EXISTS(
             SELECT 1 FROM media_files f
             WHERE f.media_item_id = media_items.id AND f.availability = 'online'
         ) THEN 1 ELSE 0 END",
        [],
    )?;
    Ok(())
}

fn sanitize_fts_query(raw: &str) -> String {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .map(|w| {
            let clean: String = w
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            clean
        })
        // FTS5 rejects punctuation-only tokens like `"-"` or `"_"` — require >= 1 alphanumeric char!
        .filter(|w| w.chars().any(|c| c.is_alphanumeric()))
        .map(|w| format!("\"{w}\"*"))
        .collect();
    tokens.join(" ")
}

fn map_storage_source(row: &Row<'_>) -> rusqlite::Result<StorageSource> {
    Ok(StorageSource {
        id: row.get(0)?,
        name: row.get(1)?,
        root_path: row.get(2)?,
        source_kind: row.get(3)?,
        library_type: row.get(4)?,
        is_hdd: row.get::<_, i64>(5)? != 0,
        volume_fingerprint: row.get(6)?,
        watch_enabled: row.get::<_, i64>(7)? != 0,
        is_online: row.get::<_, i64>(8)? != 0,
        last_seen_online_at: row.get(9)?,
        last_scan_started_at: row.get(10)?,
        last_scan_finished_at: row.get(11)?,
        last_scan_error: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn map_media_summary_base(row: &Row<'_>) -> rusqlite::Result<MediaItemSummary> {
    let genres_json: String = row.get(10)?;
    let genres: Vec<String> = serde_json::from_str(&genres_json).unwrap_or_default();
    Ok(MediaItemSummary {
        id: row.get(0)?,
        kind: row.get(1)?,
        canonical_key: row.get(2)?,
        title: row.get(3)?,
        original_title: row.get(4)?,
        sort_title: row.get(5)?,
        artist_or_author: row.get(6)?,
        collection_name: row.get(7)?,
        release_year: row.get(8)?,
        overview: row.get(9)?,
        genres,
        poster_path: row.get(11)?,
        backdrop_path: row.get(12)?,
        logo_path: row.get(13)?,
        folder_watched_hint: row.get::<_, i64>(14)? != 0,
        has_online_files: row.get::<_, i64>(15)? != 0,
        added_at: row.get(16)?,
        updated_at: row.get(17)?,
        file_count: row.get(18)?,
        episode_count: row.get(19)?,
        primary_file_id: row.get(20)?,
        rating: None,
        latest_progress: None,
        in_my_watchlist: false,
        linked_group_watchlists: Vec::new(),
        member_ratings: Vec::new(),
        franchise_key: None,
        franchise_title: None,
        franchise_count: 0,
    })
}

fn map_media_file_base(row: &Row<'_>) -> rusqlite::Result<MediaFileRecord> {
    Ok(MediaFileRecord {
        id: row.get(0)?,
        storage_source_id: row.get(1)?,
        media_item_id: row.get(2)?,
        episode_id: row.get(3)?,
        relative_path: row.get(4)?,
        absolute_path: row.get(5)?,
        file_name: row.get(6)?,
        extension: row.get(7)?,
        size_bytes: row.get(8)?,
        mtime_unix: row.get(9)?,
        content_hash: row.get(10)?,
        availability: row.get(11)?,
        media_role: row.get(12)?,
        companion_preview_path: row.get(13)?,
        companion_preview_size: row.get(14)?,
        track_number: row.get(15)?,
        disc_number: row.get(16)?,
        release_group: row.get(17)?,
        resolution_label: row.get(18)?,
        video_codec_hint: row.get(19)?,
        source_hint: row.get(20)?,
        edition_tag: row.get(21)?,
        container_format: row.get(22)?,
        duration_ms: row.get(23)?,
        bitrate_bps: row.get(24)?,
        width: row.get(25)?,
        height: row.get(26)?,
        video_codec: row.get(27)?,
        video_profile: row.get(28)?,
        video_bit_depth: row.get(29)?,
        hdr_format: row.get(30)?,
        streams_json: row.get(31)?,
        chapters_json: row.get(32)?,
        extra_meta_json: row.get(33)?,
        ffprobe_probed_at: row.get(34)?,
        external_subtitles: Vec::new(),
    })
}

fn map_external_subtitle(row: &Row<'_>) -> rusqlite::Result<ExternalSubtitleRecord> {
    Ok(ExternalSubtitleRecord {
        id: row.get(0)?,
        media_file_id: row.get(1)?,
        relative_path: row.get(2)?,
        absolute_path: row.get(3)?,
        format: row.get(4)?,
        language_code: row.get(5)?,
        title: row.get(6)?,
        is_forced: row.get::<_, i64>(7)? != 0,
        is_sdh: row.get::<_, i64>(8)? != 0,
    })
}

fn map_watch_progress(row: &Row<'_>) -> rusqlite::Result<WatchProgressRecord> {
    Ok(WatchProgressRecord {
        content_hash: row.get(0)?,
        media_item_id: row.get(1)?,
        episode_id: row.get(2)?,
        position_ms: row.get(3)?,
        duration_ms: row.get(4)?,
        locator: row.get(5)?,
        progress_percent: row.get(6)?,
        completed: row.get::<_, i64>(7)? != 0,
        play_count: row.get(8)?,
        manual_override: row.get::<_, i64>(9)? != 0,
        last_audio_stream_idx: row.get(10)?,
        last_sub_stream_idx: row.get(11)?,
        last_external_sub_id: row.get(12)?,
        last_device_id: row.get(13)?,
        client_updated_at_ms: row.get(14)?,
        server_received_at_ms: row.get(15)?,
        sync_version: row.get(16)?,
    })
}

pub(crate) fn load_all_video_summaries_base(
    conn: &rusqlite::Connection,
) -> DbResult<Vec<MediaItemSummary>> {
    let sql = format!(
        "{MEDIA_SUMMARY_SELECT}
         WHERE m.kind IN ('movie', 'series', 'anime')
         ORDER BY m.sort_title ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], map_media_summary_base)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(crate) fn load_media_summaries_by_ids(
    conn: &rusqlite::Connection,
    profile_id: &str,
    ids: &[String],
) -> DbResult<Vec<MediaItemSummary>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let summary_sql = format!("{MEDIA_SUMMARY_SELECT} WHERE m.id = ?1");
    let mut stmt = conn.prepare_cached(&summary_sql)?;
    let mut items = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(it) = stmt
            .query_row(params![id], map_media_summary_base)
            .optional()?
        {
            items.push(it);
        }
    }
    drop(stmt);
    items = filter_summaries_for_kids_conn(conn, profile_id, items)?;
    enrich_profile_context_batch(conn, profile_id, &mut items)?;
    annotate_franchise_membership_conn(conn, &mut items)?;
    Ok(items)
}

/// Bulk-loads all ratings and latest watch-progress records for a profile in 2 fast SQL queries,
/// avoiding N+1 per-item queries when rendering 3,800+ music artists or 14,600+ books!
pub(crate) fn load_all_profile_ratings_and_progress(
    conn: &rusqlite::Connection,
    profile_id: &str,
) -> DbResult<(
    std::collections::HashMap<String, UserRating>,
    std::collections::HashMap<String, WatchProgressRecord>,
)> {
    let mut ratings = std::collections::HashMap::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT media_item_id, score_10, is_favorite, is_masterpiece, notes, rated_at_ms, updated_at_ms
             FROM user_ratings WHERE profile_id = ?1",
        )?;
        let rows = stmt.query_map(params![profile_id], |r| {
            Ok(UserRating {
                media_item_id: r.get(0)?,
                score_10: r.get(1)?,
                is_favorite: r.get::<_, i64>(2)? != 0,
                is_masterpiece: r.get::<_, i64>(3)? != 0,
                notes: r.get(4)?,
                rated_at_ms: r.get(5)?,
                updated_at_ms: r.get(6)?,
            })
        })?;
        for r in rows {
            let ur = r?;
            ratings.insert(ur.media_item_id.clone(), ur);
        }
    }

    let mut progress = std::collections::HashMap::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT content_hash, media_item_id, episode_id, position_ms, duration_ms,
                    locator, progress_percent, completed, play_count, manual_override,
                    last_audio_stream_idx, last_sub_stream_idx, last_external_sub_id,
                    last_device_id, client_updated_at_ms, server_received_at_ms, sync_version
             FROM watch_progress
             WHERE profile_id = ?1 AND media_item_id IS NOT NULL
             ORDER BY client_updated_at_ms DESC",
        )?;
        let rows = stmt.query_map(params![profile_id], map_watch_progress)?;
        for r in rows {
            let wp = r?;
            if let Some(ref mid) = wp.media_item_id {
                progress.entry(mid.clone()).or_insert(wp);
            }
        }
    }

    Ok((ratings, progress))
}

fn load_rating(
    conn: &rusqlite::Connection,
    profile_id: &str,
    media_item_id: &str,
) -> DbResult<Option<UserRating>> {
    conn.query_row(
        "SELECT media_item_id, score_10, is_favorite, is_masterpiece, notes, rated_at_ms, updated_at_ms
         FROM user_ratings WHERE profile_id = ?1 AND media_item_id = ?2",
        params![profile_id, media_item_id],
        |r| {
            Ok(UserRating {
                media_item_id: r.get(0)?,
                score_10: r.get(1)?,
                is_favorite: r.get::<_, i64>(2)? != 0,
                is_masterpiece: r.get::<_, i64>(3)? != 0,
                notes: r.get(4)?,
                rated_at_ms: r.get(5)?,
                updated_at_ms: r.get(6)?,
            })
        },
    )
    .optional()
    .map_err(DbError::from)
}

fn load_track_preferences(
    conn: &rusqlite::Connection,
    profile_id: &str,
    media_item_id: &str,
) -> DbResult<Option<TrackPreferences>> {
    conn.query_row(
        "SELECT media_item_id, preferred_audio_lang, preferred_audio_title,
                preferred_sub_lang, preferred_sub_format, subtitles_enabled, updated_at_ms
         FROM track_preferences WHERE profile_id = ?1 AND media_item_id = ?2",
        params![profile_id, media_item_id],
        |r| {
            Ok(TrackPreferences {
                media_item_id: r.get(0)?,
                preferred_audio_lang: r.get(1)?,
                preferred_audio_title: r.get(2)?,
                preferred_sub_lang: r.get(3)?,
                preferred_sub_format: r.get(4)?,
                subtitles_enabled: r.get::<_, i64>(5)? != 0,
                updated_at_ms: r.get(6)?,
            })
        },
    )
    .optional()
    .map_err(DbError::from)
}

fn load_progress_by_hash(
    conn: &rusqlite::Connection,
    profile_id: &str,
    content_hash: &str,
) -> DbResult<Option<WatchProgressRecord>> {
    conn.query_row(
        "SELECT content_hash, media_item_id, episode_id, position_ms, duration_ms,
                locator, progress_percent, completed, play_count, manual_override,
                last_audio_stream_idx, last_sub_stream_idx, last_external_sub_id,
                last_device_id, client_updated_at_ms, server_received_at_ms, sync_version
         FROM watch_progress WHERE profile_id = ?1 AND content_hash = ?2",
        params![profile_id, content_hash],
        map_watch_progress,
    )
    .optional()
    .map_err(DbError::from)
}

fn load_external_subtitles(
    conn: &rusqlite::Connection,
    media_file_id: &str,
) -> DbResult<Vec<ExternalSubtitleRecord>> {
    let mut sub_stmt = conn.prepare(
        "SELECT id, media_file_id, relative_path, absolute_path, format,
                language_code, title, is_forced, is_sdh
         FROM external_subtitles WHERE media_file_id = ?1 ORDER BY language_code ASC",
    )?;
    let subs = sub_stmt
        .query_map(params![media_file_id], map_external_subtitle)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(subs)
}

fn load_media_files_for_item(
    conn: &rusqlite::Connection,
    media_item_id: &str,
) -> DbResult<Vec<MediaFileRecord>> {
    let sql = format!(
        "{MEDIA_FILE_SELECT}
         WHERE media_item_id = ?1
         ORDER BY availability ASC, COALESCE(disc_number, 0) ASC,
                  COALESCE(track_number, 0) ASC, relative_path ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut files = stmt
        .query_map(params![media_item_id], map_media_file_base)?
        .collect::<Result<Vec<_>, _>>()?;

    // Batch-load all external subtitles for this media item in ONE query (eliminates 4,936 N+1 queries on photo albums!)
    let mut sub_stmt = conn.prepare(
        "SELECT s.id, s.media_file_id, s.relative_path, s.absolute_path, s.format,
                s.language_code, s.title, s.is_forced, s.is_sdh
         FROM external_subtitles s
         JOIN media_files f ON f.id = s.media_file_id
         WHERE f.media_item_id = ?1
         ORDER BY s.media_file_id ASC, s.language_code ASC",
    )?;
    let mut subs_by_file: HashMap<String, Vec<ExternalSubtitleRecord>> = HashMap::new();
    for row in sub_stmt.query_map(params![media_item_id], map_external_subtitle)? {
        let sub = row?;
        subs_by_file
            .entry(sub.media_file_id.clone())
            .or_default()
            .push(sub);
    }

    for f in &mut files {
        if let Some(subs) = subs_by_file.remove(&f.id) {
            f.external_subtitles = subs;
        }
    }

    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_sync_lww_conflict_resolution_and_delta_pull() {
        let db = Database::open_in_memory().unwrap();
        let hash = "v1:deadbeef";

        let r1 = db
            .upsert_watch_progress(&WatchProgressUpsert {
                content_hash: hash.into(),
                position_ms: 720_000,
                duration_ms: 1_440_000,
                locator: None,
                progress_percent: None,
                completed: None,
                manual_override: false,
                last_audio_stream_idx: Some(1),
                last_sub_stream_idx: Some(2),
                last_external_sub_id: None,
                device_id: Some("pc-1".into()),
                client_updated_at_ms: Some(1_000),
            })
            .unwrap();
        assert_eq!(r1.position_ms, 720_000);
        assert_eq!(r1.sync_version, 1);

        let stale = db
            .sync_watch_progress_batch(
                &[WatchProgressUpsert {
                    content_hash: hash.into(),
                    position_ms: 300_000,
                    duration_ms: 1_440_000,
                    locator: None,
                    progress_percent: None,
                    completed: None,
                    manual_override: false,
                    last_audio_stream_idx: None,
                    last_sub_stream_idx: None,
                    last_external_sub_id: None,
                    device_id: Some("phone-1".into()),
                    client_updated_at_ms: Some(900),
                }],
                Some(0),
            )
            .unwrap();
        assert_eq!(stale.applied, 0);
        assert_eq!(stale.skipped_stale, 1);
        assert_eq!(stale.delta_records[0].position_ms, 720_000);

        let fresh = db
            .sync_watch_progress_batch(
                &[WatchProgressUpsert {
                    content_hash: hash.into(),
                    position_ms: 1_380_000,
                    duration_ms: 1_440_000,
                    locator: None,
                    progress_percent: None,
                    completed: None,
                    manual_override: false,
                    last_audio_stream_idx: None,
                    last_sub_stream_idx: None,
                    last_external_sub_id: None,
                    device_id: Some("phone-1".into()),
                    client_updated_at_ms: Some(2_000),
                }],
                Some(1),
            )
            .unwrap();
        assert_eq!(fresh.applied, 1);
        assert_eq!(fresh.current_sync_version, 2);
        assert!(fresh.delta_records[0].completed);
        assert_eq!(fresh.delta_records[0].play_count, 1);
    }

    #[test]
    fn rating_validation_and_ebook_locator_and_fts_artist_search() {
        let db = Database::open_in_memory().unwrap();
        let src = db
            .upsert_storage_source(&CreateStorageSource {
                name: "Bücher".into(),
                root_path: "E:\\Bücher".into(),
                source_kind: "local_disk".into(),
                library_type: "book".into(),
                is_hdd: true,
                watch_enabled: true,
            })
            .unwrap();

        db.upsert_scanned_file(
            &UpsertScannedFileInput {
                storage_source_id: src.id.clone(),
                kind: "book".into(),
                canonical_key: "book:ellis-bret-easton:american-psycho".into(),
                title: "American Psycho".into(),
                sort_title: "american psycho".into(),
                artist_or_author: Some("Ellis, Bret Easton".into()),
                collection_name: None,
                genres: vec!["Thriller".into()],
                folder_watched_hint: false,
                release_year: Some(1991),
                season_number: None,
                episode_number: None,
                episode_end_number: None,
                episode_sub_number: None,
                absolute_number: None,
                special_tag: None,
                episode_title: None,
                relative_path: "!Ellis, Bret Easton - American Psycho.epub".into(),
                absolute_path: "E:\\Bücher\\!Ellis, Bret Easton - American Psycho.epub".into(),
                file_name: "!Ellis, Bret Easton - American Psycho.epub".into(),
                extension: "epub".into(),
                size_bytes: 512_000,
                mtime_unix: 100,
                content_hash: "v1:bookabc".into(),
                media_role: "ebook".into(),
                companion_preview_path: None,
                companion_preview_size: None,
                track_number: None,
                disc_number: None,
                extra_meta_json: None,
                release_group: None,
                resolution_label: None,
                video_codec_hint: None,
                source_hint: None,
                edition_tag: None,
                overview: None,
                poster_path: None,
                backdrop_path: None,
                logo_path: None,
                thumb_path: None,
            },
            &[],
        )
        .unwrap();

        // FTS5 searches author name too!
        let found = db
            .query_media(&MediaQueryFilter {
                q: Some("Ellis".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "American Psycho");

        // EPUB locator bookmark persists cleanly
        let prog = db
            .upsert_watch_progress(&WatchProgressUpsert {
                content_hash: "v1:bookabc".into(),
                position_ms: 0,
                duration_ms: 0,
                locator: Some("epubcfi(/6/14!/4/2/1:0)".into()),
                progress_percent: Some(42.5),
                completed: Some(false),
                manual_override: false,
                last_audio_stream_idx: None,
                last_sub_stream_idx: None,
                last_external_sub_id: None,
                device_id: Some("ipad".into()),
                client_updated_at_ms: Some(5000),
            })
            .unwrap();
        assert_eq!(prog.locator.as_deref(), Some("epubcfi(/6/14!/4/2/1:0)"));

        let id = &found[0].id;
        assert!(db
            .upsert_user_rating(
                id,
                &UserRatingUpsert {
                    score_10: Some(8.3),
                    is_favorite: false,
                    is_masterpiece: false,
                    notes: None,
                    tags: None,
                    member_ratings: None,
                }
            )
            .is_err());

        let ok = db
            .upsert_user_rating(
                id,
                &UserRatingUpsert {
                    score_10: Some(9.5),
                    is_favorite: true,
                    is_masterpiece: true,
                    notes: Some("Klassiker".into()),
                    tags: Some(vec!["Kult".into()]),
                    member_ratings: None,
                },
            )
            .unwrap();
        assert_eq!(ok.score_10, Some(9.5));
    }

    #[test]
    fn household_profiles_duo_isolation_cowatch_watchlist_kids_and_franchises() {
        let db = Database::open_in_memory().unwrap();

        // 1. Seeded profiles exist (Basti, Rolo, Bärbel + linked Duo Rolo & Bärbel)
        let profiles = db.list_profiles().unwrap();
        assert!(profiles.iter().any(|p| p.id == "basti" && !p.is_group && !p.is_kids));
        assert!(profiles.iter().any(|p| p.id == "rolo" && p.linked_groups.iter().any(|g| g.id == "rolo_baerbel")));
        assert!(profiles.iter().any(|p| p.id == "baerbel" && p.linked_groups.iter().any(|g| g.id == "rolo_baerbel")));
        let duo = profiles.iter().find(|p| p.id == "rolo_baerbel").unwrap();
        assert!(duo.is_group);
        assert_eq!(duo.members.len(), 2);

        // Parent PIN is NOT required while no Kids profile exists!
        let pin_state = db.get_parental_pin_state().unwrap();
        assert!(!pin_state.has_kids_profiles);
        assert!(!pin_state.pin_required_for_adults);

        // Create sample source + Harry Potter 1 & 2 + Cowboy Bebop Series & Movie
        let src = db
            .upsert_storage_source(&CreateStorageSource {
                name: "TestHDD".into(),
                root_path: r"D:\Filme".into(),
                source_kind: "local_disk".into(),
                library_type: "movie".into(),
                is_hdd: true,
                watch_enabled: true,
            })
            .unwrap();

        let make_item = |title: &str, kind: &str, year: Option<i64>, col: Option<&str>, hash: &str| {
            let (file_id, _) = db
                .upsert_scanned_file(
                    &UpsertScannedFileInput {
                        storage_source_id: src.id.clone(),
                        kind: kind.into(),
                        canonical_key: format!("{kind}:{hash}"),
                        title: title.into(),
                        sort_title: title.to_lowercase(),
                        artist_or_author: None,
                        collection_name: col.map(String::from),
                        genres: vec![],
                        folder_watched_hint: false,
                        release_year: year,
                        season_number: None,
                        episode_number: None,
                        episode_end_number: None,
                        episode_sub_number: None,
                        absolute_number: None,
                        special_tag: None,
                        episode_title: None,
                        relative_path: format!("{hash}.mkv"),
                        absolute_path: format!(r"D:\Filme\{hash}.mkv"),
                        file_name: format!("{hash}.mkv"),
                        extension: "mkv".into(),
                        size_bytes: 1_000_000,
                        mtime_unix: 1000,
                        content_hash: hash.into(),
                        media_role: "video".into(),
                        companion_preview_path: None,
                        companion_preview_size: None,
                        track_number: None,
                        disc_number: None,
                        extra_meta_json: None,
                        release_group: None,
                        resolution_label: Some("1080p".into()),
                        video_codec_hint: Some("h264".into()),
                        source_hint: None,
                        edition_tag: None,
                        overview: None,
                        poster_path: None,
                        backdrop_path: None,
                        logo_path: None,
                        thumb_path: None,
                    },
                    &[],
                )
                .unwrap();
            db.get_media_file(&file_id).unwrap().media_item_id
        };

        let hp1 = make_item("1 - Harry Potter und der Stein der Weisen", "movie", Some(2001), Some("Harry Potter"), "v1:hp1");
        let hp2 = make_item("2 - Harry Potter und die Kammer des Schreckens", "movie", Some(2002), Some("Harry Potter"), "v1:hp2");
        let cb_series = make_item("Cowboy Bebop", "anime", Some(1998), None, "v1:cb_ep1");
        let cb_movie = make_item("Cowboy Bebop - The Movie", "movie", Some(2001), Some("Cowboy Bebop"), "v1:cb_mov");

        // 2. Strict Solo vs Duo Watch Progress Isolation on the SAME content_hash!
        db.upsert_watch_progress_for_profile(
            "rolo",
            &WatchProgressUpsert {
                content_hash: "v1:hp1".into(),
                position_ms: 1_800_000,
                duration_ms: 7_200_000,
                locator: None,
                progress_percent: None,
                completed: Some(false),
                manual_override: false,
                last_audio_stream_idx: None,
                last_sub_stream_idx: None,
                last_external_sub_id: None,
                device_id: Some("pc".into()),
                client_updated_at_ms: Some(1000),
            },
        )
        .unwrap();
        db.upsert_watch_progress_for_profile(
            "rolo_baerbel",
            &WatchProgressUpsert {
                content_hash: "v1:hp1".into(),
                position_ms: 600_000,
                duration_ms: 7_200_000,
                locator: None,
                progress_percent: None,
                completed: Some(false),
                manual_override: false,
                last_audio_stream_idx: None,
                last_sub_stream_idx: None,
                last_external_sub_id: None,
                device_id: Some("tv".into()),
                client_updated_at_ms: Some(2000),
            },
        )
        .unwrap();

        let p_rolo = db.get_progress_by_hash_for_profile("rolo", "v1:hp1").unwrap().unwrap();
        let p_duo = db.get_progress_by_hash_for_profile("rolo_baerbel", "v1:hp1").unwrap().unwrap();
        let p_basti = db.get_progress_by_hash_for_profile("basti", "v1:hp1").unwrap();
        assert_eq!(p_rolo.position_ms, 1_800_000);
        assert_eq!(p_duo.position_ms, 600_000);
        assert!(p_basti.is_none());

        // 3. Co-Watch Scoring inside Duo attributes individual scores to Rolo & Bärbel AND computes Duo average!
        let duo_rating = db
            .upsert_user_rating_for_profile(
                "rolo_baerbel",
                &hp1,
                &UserRatingUpsert {
                    score_10: None,
                    is_favorite: true,
                    is_masterpiece: false,
                    notes: Some("Gemeinsamer Filmabend".into()),
                    tags: None,
                    member_ratings: Some(vec![
                        MemberRatingInput {
                            profile_id: "rolo".into(),
                            score_10: Some(8.0),
                            is_favorite: false,
                            is_masterpiece: false,
                            notes: None,
                        },
                        MemberRatingInput {
                            profile_id: "baerbel".into(),
                            score_10: Some(9.0),
                            is_favorite: true,
                            is_masterpiece: false,
                            notes: None,
                        },
                    ]),
                },
            )
            .unwrap();
        assert_eq!(duo_rating.score_10, Some(8.5));
        let detail_rolo = db.get_media_detail_for_profile("rolo", &hp1).unwrap();
        assert_eq!(detail_rolo.item.rating.as_ref().unwrap().score_10, Some(8.0));
        let detail_baerbel = db.get_media_detail_for_profile("baerbel", &hp1).unwrap();
        assert_eq!(detail_baerbel.item.rating.as_ref().unwrap().score_10, Some(9.0));
        assert_eq!(detail_rolo.item.member_ratings.len(), 2);

        // 4. Separate Watchlists + Cross-Visibility Badge inside Solo profile!
        assert!(db.toggle_watchlist_item("rolo_baerbel", &hp2).unwrap());
        let rolo_home = db.get_home_shelves_for_profile("rolo").unwrap();
        assert!(!rolo_home.my_watchlist.iter().any(|x| x.id == hp2));
        assert_eq!(rolo_home.linked_watchlists.len(), 1);
        assert_eq!(rolo_home.linked_watchlists[0].profile_id, "rolo_baerbel");
        assert!(rolo_home.linked_watchlists[0].items.iter().any(|x| x.id == hp2));
        let rolo_movies = db.query_media_for_profile("rolo", &MediaQueryFilter { kind: Some("movie".into()), ..Default::default() }).unwrap();
        let hp2_card = rolo_movies.iter().find(|x| x.id == hp2).unwrap();
        assert!(!hp2_card.in_my_watchlist);
        assert_eq!(hp2_card.linked_group_watchlists.len(), 1);
        assert_eq!(hp2_card.linked_group_watchlists[0].profile_name, "Rolo & Bärbel");

        // 5. Crunchyroll-Style Franchise Grouping (Harry Potter 1->2 & Cowboy Bebop Series+Movie)
        let franchises = db.list_franchises_for_profile("basti", None).unwrap();
        let hp_fr = franchises.iter().find(|f| f.title == "Harry Potter").unwrap();
        assert_eq!(hp_fr.item_count, 2);
        assert_eq!(hp_fr.items[0].id, hp1);
        assert_eq!(hp_fr.items[1].id, hp2);
        let cb_fr = franchises.iter().find(|f| f.title == "Cowboy Bebop").unwrap();
        assert_eq!(cb_fr.item_count, 2);
        assert_eq!(cb_fr.items[0].id, cb_series);
        assert_eq!(cb_fr.items[1].id, cb_movie);

        // 6. Kids Mode: Allowlist filtering + Conditional Eltern-PIN + Watchtimer + Bonus time
        let kid = db
            .create_profile(&CreateProfileInput {
                name: "Kids".into(),
                avatar_key: "🧒".into(),
                avatar_color: "#16a34a".into(),
                is_group: false,
                member_ids: vec![],
                is_kids: true,
                kids_policy: Some("allowlist".into()),
                kids_allowed_kinds: Some(vec!["movie".into(), "anime".into()]),
                kids_blocked_genres: Some(vec!["Horror".into()]),
                kids_daily_limit_minutes: Some(30),
                kids_bedtime_start: None,
                kids_bedtime_end: None,
                parental_pin: Some("1234".into()),
            })
            .unwrap();
        let pin_after = db.get_parental_pin_state().unwrap();
        assert!(pin_after.has_kids_profiles);
        assert!(pin_after.pin_configured);
        assert!(pin_after.pin_required_for_adults);
        assert!(db.verify_parental_pin("1234").unwrap());
        assert!(!db.verify_parental_pin("9999").unwrap());

        // Initially allowlist is empty -> Kid sees 0 movies
        let kid_movies_0 = db.query_media_for_profile(&kid.id, &MediaQueryFilter { kind: Some("movie".into()), ..Default::default() }).unwrap();
        assert!(kid_movies_0.is_empty());

        // Parent approves Harry Potter 1 -> Kid sees ONLY HP1!
        db.set_kids_item_rule(&kid.id, &hp1, Some("allow")).unwrap();
        let kid_movies_1 = db.query_media_for_profile(&kid.id, &MediaQueryFilter { kind: Some("movie".into()), ..Default::default() }).unwrap();
        assert_eq!(kid_movies_1.len(), 1);
        assert_eq!(kid_movies_1[0].id, hp1);

        // Watchtimer enforcement & Bonus time unlock
        for _ in 0..3 {
            db.record_kids_watch_seconds(&kid.id, 600).unwrap();
        }
        let status_expired = db.get_kids_parental_status(&kid.id).unwrap();
        assert!(!status_expired.playback_allowed);
        assert_eq!(status_expired.remaining_seconds, Some(0));
        let status_bonus = db.grant_kids_bonus_minutes(&kid.id, 15).unwrap();
        assert!(status_bonus.playback_allowed);
        assert_eq!(status_bonus.remaining_seconds, Some(900));
    }

    #[test]
    fn groups_book_series_and_authors_in_reading_order() {
        let db = Database::open_in_memory().unwrap();
        let src = db
            .upsert_storage_source(&CreateStorageSource {
                name: "Bücher".into(),
                root_path: r"E:\Bücher".into(),
                source_kind: "local_disk".into(),
                library_type: "book".into(),
                is_hdd: true,
                watch_enabled: true,
            })
            .unwrap();

        let add_book = |title: &str, author: &str, fname: &str, hash: &str| {
            let (fid, _) = db
                .upsert_scanned_file(
                    &UpsertScannedFileInput {
                        storage_source_id: src.id.clone(),
                        kind: "book".into(),
                        canonical_key: format!("book:{hash}"),
                        title: title.into(),
                        sort_title: title.to_lowercase(),
                        artist_or_author: Some(author.into()),
                        collection_name: None,
                        genres: vec![],
                        folder_watched_hint: false,
                        release_year: None,
                        season_number: None,
                        episode_number: None,
                        episode_end_number: None,
                        episode_sub_number: None,
                        absolute_number: None,
                        special_tag: None,
                        episode_title: None,
                        relative_path: fname.into(),
                        absolute_path: format!(r"E:\Bücher\{fname}"),
                        file_name: fname.into(),
                        extension: "epub".into(),
                        size_bytes: 500_000,
                        mtime_unix: 1000,
                        content_hash: hash.into(),
                        media_role: "ebook".into(),
                        companion_preview_path: None,
                        companion_preview_size: None,
                        track_number: None,
                        disc_number: None,
                        extra_meta_json: None,
                        release_group: None,
                        resolution_label: None,
                        video_codec_hint: None,
                        source_hint: None,
                        edition_tag: None,
                        overview: None,
                        poster_path: None,
                        backdrop_path: None,
                        logo_path: None,
                        thumb_path: None,
                    },
                    &[],
                )
                .unwrap();
            db.get_media_file(&fid).unwrap().media_item_id
        };

        let jc2 = add_book(
            "0207 - 1:0 für einen Gangster",
            "Horst Friedrichs",
            "Jerry Cotton - 0207 - 1 zu 0.epub",
            "v1:jc2",
        );
        let jc1 = add_book(
            "0012 - G-Man in Gefahr",
            "Susanne Wiemer",
            "Jerry Cotton - 0012 - G-Man in Gefahr.epub",
            "v1:jc1",
        );
        let sf2 = add_book(
            "Sternenfaust - 004 - Planet der sieben Monde",
            "Alfred Bekker",
            "Sternenfaust 004 - Planet der sieben Monde.epub",
            "v1:sf2",
        );
        let sf1 = add_book(
            "Sternenfaust - 001 - Ein neuer Captain",
            "Alfred Bekker",
            "Sternenfaust 001 - Ein neuer Captain.epub",
            "v1:sf1",
        );
        let _ch1 = add_book(
            "Die Tote in der Bibliothek",
            "Christie, Agatha",
            "Christie, Agatha - Die Tote in der Bibliothek.epub",
            "v1:ch1",
        );
        let _ch2 = add_book(
            "Mord im Orient-Express",
            "Agatha Christie",
            "Agatha Christie - Mord im Orient-Express.epub",
            "v1:ch2",
        );

        let grouped = db
            .list_grouped_books_for_profile("basti", "series", None, None, None, false, true, 50, 0)
            .unwrap();
        assert_eq!(grouped.total_books, 6);
        assert_eq!(grouped.series_count, 2);

        let jc_detail = db
            .get_book_group_detail_for_profile("basti", "series", "jerry-cotton", None, 50, 0)
            .unwrap();
        assert_eq!(jc_detail.total_books, 2);
        assert_eq!(jc_detail.books[0].item.id, jc1);
        assert_eq!(jc_detail.books[0].book_number, Some(12));
        assert_eq!(jc_detail.books[1].item.id, jc2);

        let sf_detail = db
            .get_book_group_detail_for_profile("basti", "series", "sternenfaust", None, 50, 0)
            .unwrap();
        assert_eq!(sf_detail.books[0].item.id, sf1);
        assert_eq!(sf_detail.books[1].item.id, sf2);

        // Single book detail links back to its book series!
        let single_sf = db.get_media_detail_for_profile("basti", &sf1).unwrap();
        assert_eq!(single_sf.item.franchise_key.as_deref(), Some("book-series:sternenfaust"));
        assert_eq!(single_sf.item.franchise_count, 2);

        // Author mode merges "Christie, Agatha" and "Agatha Christie" into ONE author group!
        let by_author = db
            .list_grouped_books_for_profile("basti", "author", None, None, None, false, true, 50, 0)
            .unwrap();
        let agatha = by_author.entries.iter().find_map(|e| match e {
            BookCatalogEntry::Group { group } if group.key == "agatha-christie" => Some(group),
            _ => None,
        });
        assert_eq!(agatha.unwrap().book_count, 2);
    }

    #[test]
    fn clear_continue_watching_removes_only_active_profile_unfinished_progress() {
        let db = Database::open_in_memory().unwrap();
        let src = db
            .upsert_storage_source(&CreateStorageSource {
                name: "Test".into(),
                root_path: r"E:\Bücher".into(),
                source_kind: "local_disk".into(),
                library_type: "book".into(),
                is_hdd: true,
                watch_enabled: false,
            })
            .unwrap();
        let (fid, _) = db
            .upsert_scanned_file(
                &UpsertScannedFileInput {
                    storage_source_id: src.id,
                    kind: "book".into(),
                    canonical_key: "book:cw-test".into(),
                    title: "Testroman".into(),
                    sort_title: "testroman".into(),
                    artist_or_author: Some("Autor".into()),
                    collection_name: None,
                    genres: vec![],
                    folder_watched_hint: false,
                    release_year: None,
                    season_number: None,
                    episode_number: None,
                    episode_end_number: None,
                    episode_sub_number: None,
                    absolute_number: None,
                    special_tag: None,
                    episode_title: None,
                    relative_path: "test.epub".into(),
                    absolute_path: r"E:\Bücher\test.epub".into(),
                    file_name: "test.epub".into(),
                    extension: "epub".into(),
                    size_bytes: 250_000,
                    mtime_unix: 1000,
                    content_hash: "v1:cw-book".into(),
                    media_role: "ebook".into(),
                    companion_preview_path: None,
                    companion_preview_size: None,
                    track_number: None,
                    disc_number: None,
                    extra_meta_json: None,
                    release_group: None,
                    resolution_label: None,
                    video_codec_hint: None,
                    source_hint: None,
                    edition_tag: None,
                    overview: None,
                    poster_path: None,
                    backdrop_path: None,
                    logo_path: None,
                    thumb_path: None,
                },
                &[],
            )
            .unwrap();
        let media_id = db.get_media_file(&fid).unwrap().media_item_id;

        // Both Basti and Rolo start reading the book
        for pid in ["basti", "rolo"] {
            db.upsert_watch_progress_for_profile(
                pid,
                &WatchProgressUpsert {
                    content_hash: "v1:cw-book".into(),
                    position_ms: 0,
                    duration_ms: 0,
                    locator: Some("ch:2:15".into()),
                    progress_percent: Some(15.0),
                    completed: Some(false),
                    manual_override: false,
                    last_audio_stream_idx: None,
                    last_sub_stream_idx: None,
                    last_external_sub_id: None,
                    device_id: Some("web".into()),
                    client_updated_at_ms: Some(1000),
                },
            )
            .unwrap();
        }

        assert_eq!(db.get_home_shelves_for_profile("basti").unwrap().continue_watching.len(), 1);
        assert_eq!(db.get_home_shelves_for_profile("rolo").unwrap().continue_watching.len(), 1);

        // Removing from Basti's Weiterschauen clears Basti only, keeping Rolo intact!
        let removed = db.clear_continue_watching_for_profile("basti", &media_id).unwrap();
        assert_eq!(removed, 1);
        assert_eq!(db.get_home_shelves_for_profile("basti").unwrap().continue_watching.len(), 0);
        assert_eq!(db.get_home_shelves_for_profile("rolo").unwrap().continue_watching.len(), 1);
    }
}
