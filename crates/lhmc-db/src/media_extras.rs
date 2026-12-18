use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

use crate::models::{
    GenreCount, MediaSegment, MediaSegmentInput, MusicAlbumSummary, SeasonSiblingFile,
    VideoAnalysisRecord, VideoCropRect,
};
use crate::profiles::resolve_profile_id_conn;
use crate::{now_unix_secs, Database, DbError, DbResult};

const VALID_SEGMENT_TYPES: [&str; 4] = ["recap", "intro", "outro", "credits"];

pub fn compute_crop_rect(
    video_width: i64,
    video_height: i64,
    crop_w: i64,
    crop_h: i64,
    crop_x: i64,
    crop_y: i64,
) -> VideoCropRect {
    let vw = video_width.max(1);
    let vh = video_height.max(1);
    let cw = crop_w.clamp(1, vw);
    let ch = crop_h.clamp(1, vh);
    let cx = crop_x.clamp(0, vw - cw);
    let cy = crop_y.clamp(0, vh - ch);

    let v_bar_ratio = ((vh - ch) as f64) / (vh as f64);
    let h_bar_ratio = ((vw - cw) as f64) / (vw as f64);

    // Letterbox (top/bottom black bars >= 6% of total frame height) or significant pillarbox (>= 6%)
    let has_letterbox = v_bar_ratio >= 0.06 || h_bar_ratio >= 0.06;
    let scale_h = (vh as f64) / (ch as f64);
    let scale_w = (vw as f64) / (cw as f64);
    let raw_scale = if v_bar_ratio >= h_bar_ratio {
        scale_h
    } else {
        scale_w
    };
    let recommended_scale = if has_letterbox {
        raw_scale.clamp(1.0, 1.85)
    } else {
        1.0
    };

    VideoCropRect {
        video_width: vw,
        video_height: vh,
        crop_w: cw,
        crop_h: ch,
        crop_x: cx,
        crop_y: cy,
        has_letterbox,
        recommended_scale: (recommended_scale * 1000.0).round() / 1000.0,
    }
}

impl Database {
    /// Lists all distinct genres (with item counts) for the given media kind (e.g. `movie`,
    /// `series`, `anime`, `music`), respecting Kids profile restrictions if active.
    pub fn list_genres_for_profile(
        &self,
        profile_id: &str,
        kind: Option<&str>,
    ) -> DbResult<Vec<GenreCount>> {
        self.with_read_conn(|conn| {
            let _pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let mut sql = String::from(
                "SELECT genres_json FROM media_items
                 WHERE genres_json IS NOT NULL AND genres_json != '[]' AND genres_json != ''",
            );
            let mut vals: Vec<rusqlite::types::Value> = Vec::new();
            if let Some(k) = kind {
                if !k.trim().is_empty() {
                    sql.push_str(" AND kind = ?");
                    vals.push(rusqlite::types::Value::Text(k.trim().to_string()));
                }
            }
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(vals.iter()), |r| {
                r.get::<_, String>(0)
            })?;

            // Case-insensitive grouping while preserving the most frequent capitalization
            let mut counts: HashMap<String, (String, i64)> = HashMap::new();
            for row in rows {
                let raw = row?;
                let parsed: Vec<String> = serde_json::from_str(&raw).unwrap_or_default();
                let mut seen_in_item: HashSet<String> = HashSet::new();
                for g in parsed {
                    let clean = g.trim();
                    if clean.is_empty() || clean.eq_ignore_ascii_case("unknown") {
                        continue;
                    }
                    let key = clean.to_lowercase();
                    if !seen_in_item.insert(key.clone()) {
                        continue;
                    }
                    counts
                        .entry(key)
                        .and_modify(|e| e.1 += 1)
                        .or_insert_with(|| (clean.to_string(), 1));
                }
            }

            let mut list: Vec<GenreCount> = counts
                .into_values()
                .map(|(genre, count)| GenreCount { genre, count })
                .collect();
            list.sort_by(|a, b| {
                b.count
                    .cmp(&a.count)
                    .then_with(|| a.genre.to_lowercase().cmp(&b.genre.to_lowercase()))
            });
            Ok(list)
        })
    }

    pub fn list_media_segments(&self, media_file_id: &str) -> DbResult<Vec<MediaSegment>> {
        self.with_read_conn(|conn| load_segments_conn(conn, media_file_id))
    }

    pub fn get_video_analysis(&self, media_file_id: &str) -> DbResult<VideoAnalysisRecord> {
        self.with_read_conn(|conn| {
            let segments = load_segments_conn(conn, media_file_id)?;
            let row = conn
                .query_row(
                    "SELECT video_width, video_height, crop_w, crop_h, crop_x, crop_y,
                            crop_detected_at, segments_analyzed_at
                     FROM media_video_analysis
                     WHERE media_file_id = ?1",
                    params![media_file_id],
                    |r| {
                        Ok((
                            r.get::<_, Option<i64>>(0)?,
                            r.get::<_, Option<i64>>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                            r.get::<_, Option<i64>>(3)?,
                            r.get::<_, Option<i64>>(4)?,
                            r.get::<_, Option<i64>>(5)?,
                            r.get::<_, Option<i64>>(6)?,
                            r.get::<_, Option<i64>>(7)?,
                        ))
                    },
                )
                .optional()?;

            let (crop, crop_detected_at, segments_analyzed_at) = match row {
                Some((
                    Some(vw),
                    Some(vh),
                    Some(cw),
                    Some(ch),
                    Some(cx),
                    Some(cy),
                    crop_ts,
                    seg_ts,
                )) => (
                    Some(compute_crop_rect(vw, vh, cw, ch, cx, cy)),
                    crop_ts,
                    seg_ts,
                ),
                Some((_, _, _, _, _, _, crop_ts, seg_ts)) => (None, crop_ts, seg_ts),
                None => (None, None, None),
            };

            Ok(VideoAnalysisRecord {
                media_file_id: media_file_id.to_string(),
                crop,
                segments,
                crop_detected_at,
                segments_analyzed_at,
            })
        })
    }

    pub fn save_video_crop_analysis(
        &self,
        media_file_id: &str,
        crop: Option<&VideoCropRect>,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            if let Some(c) = crop {
                conn.execute(
                    "INSERT INTO media_video_analysis (
                        media_file_id, video_width, video_height, crop_w, crop_h, crop_x, crop_y,
                        crop_detected_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(media_file_id) DO UPDATE SET
                        video_width = excluded.video_width,
                        video_height = excluded.video_height,
                        crop_w = excluded.crop_w,
                        crop_h = excluded.crop_h,
                        crop_x = excluded.crop_x,
                        crop_y = excluded.crop_y,
                        crop_detected_at = excluded.crop_detected_at",
                    params![
                        media_file_id,
                        c.video_width,
                        c.video_height,
                        c.crop_w,
                        c.crop_h,
                        c.crop_x,
                        c.crop_y,
                        now
                    ],
                )?;
            } else {
                conn.execute(
                    "INSERT INTO media_video_analysis (media_file_id, crop_detected_at)
                     VALUES (?1, ?2)
                     ON CONFLICT(media_file_id) DO UPDATE SET crop_detected_at = excluded.crop_detected_at",
                    params![media_file_id, now],
                )?;
            }
            Ok(())
        })
    }

    /// Replaces auto-detected segments for `media_file_id` while preserving any manual user segments,
    /// and marks `segments_analyzed_at` so future plays are instant.
    pub fn replace_auto_media_segments(
        &self,
        media_file_id: &str,
        segments: &[MediaSegmentInput],
    ) -> DbResult<Vec<MediaSegment>> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM media_segments WHERE media_file_id = ?1 AND source != 'manual'",
                params![media_file_id],
            )?;
            let manual_types: HashSet<String> = {
                let mut st = tx.prepare(
                    "SELECT segment_type FROM media_segments WHERE media_file_id = ?1 AND source = 'manual'",
                )?;
                let rows = st.query_map(params![media_file_id], |r| r.get::<_, String>(0))?;
                rows.filter_map(Result::ok).collect()
            };
            for seg in segments {
                let stype = seg.segment_type.trim().to_ascii_lowercase();
                if !VALID_SEGMENT_TYPES.contains(&stype.as_str()) {
                    continue;
                }
                if manual_types.contains(&stype) {
                    continue;
                }
                if seg.end_ms <= seg.start_ms + 3000 {
                    continue;
                }
                let id = Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO media_segments (
                        id, media_file_id, segment_type, start_ms, end_ms, source, confidence, label, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        id,
                        media_file_id,
                        stype,
                        seg.start_ms.max(0),
                        seg.end_ms,
                        seg.source,
                        seg.confidence,
                        seg.label,
                        now
                    ],
                )?;
            }
            tx.execute(
                "INSERT INTO media_video_analysis (media_file_id, segments_analyzed_at)
                 VALUES (?1, ?2)
                 ON CONFLICT(media_file_id) DO UPDATE SET segments_analyzed_at = excluded.segments_analyzed_at",
                params![media_file_id, now],
            )?;
            tx.commit()?;
            load_segments_conn(conn, media_file_id)
        })
    }

    pub fn upsert_manual_media_segment(
        &self,
        media_file_id: &str,
        seg: &MediaSegmentInput,
    ) -> DbResult<Vec<MediaSegment>> {
        let stype = seg.segment_type.trim().to_ascii_lowercase();
        if !VALID_SEGMENT_TYPES.contains(&stype.as_str()) {
            return Err(DbError::Validation(format!(
                "invalid segment_type '{}'",
                seg.segment_type
            )));
        }
        if seg.end_ms <= seg.start_ms + 2000 {
            return Err(DbError::Validation(
                "segment end_ms must be at least 2s after start_ms".into(),
            ));
        }
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM media_segments WHERE media_file_id = ?1 AND segment_type = ?2",
                params![media_file_id, &stype],
            )?;
            let id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO media_segments (
                    id, media_file_id, segment_type, start_ms, end_ms, source, confidence, label, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 'manual', 1.0, ?6, ?7)",
                params![
                    id,
                    media_file_id,
                    &stype,
                    seg.start_ms.max(0),
                    seg.end_ms,
                    seg.label,
                    now
                ],
            )?;
            tx.commit()?;
            load_segments_conn(conn, media_file_id)
        })
    }

    /// Returns sibling episodes from the same season (excluding `media_file_id`) so the
    /// cross-episode audio intro/outro detector can match recurring theme music cleanly!
    pub fn list_season_sibling_files(&self, media_file_id: &str) -> DbResult<Vec<SeasonSiblingFile>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT f2.id, f2.media_item_id, e2.episode_number, f2.absolute_path, f2.duration_ms
                 FROM media_files f1
                 JOIN episodes e1 ON e1.id = f1.episode_id
                 JOIN episodes e2 ON e2.season_id = e1.season_id AND e2.id != e1.id
                 JOIN media_files f2 ON f2.episode_id = e2.id AND f2.availability = 'online'
                 WHERE f1.id = ?1
                 ORDER BY ABS(e2.episode_number - e1.episode_number) ASC, e2.episode_number ASC
                 LIMIT 4",
            )?;
            let rows = stmt
                .query_map(params![media_file_id], |r| {
                    Ok(SeasonSiblingFile {
                        file_id: r.get(0)?,
                        media_item_id: r.get(1)?,
                        episode_number: r.get(2)?,
                        absolute_path: r.get(3)?,
                        duration_ms: r.get(4)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Persists parsed audio tags (`album`, `genre`, `year`, `title`, `track`, `disc`, `has_cover`)
    /// for a music artist's files in one atomic SQLite transaction and merges discovered genres
    /// into the artist's `media_items.genres_json`.
    pub fn update_music_files_tags_batch(
        &self,
        media_item_id: &str,
        file_updates: &[(String, Option<i64>, Option<i64>, String)],
        item_genres: &[String],
        item_year: Option<i64>,
    ) -> DbResult<()> {
        if file_updates.is_empty() && item_genres.is_empty() {
            return Ok(());
        }
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            for (fid, track_num, disc_num, extra_json) in file_updates {
                tx.execute(
                    "UPDATE media_files
                     SET track_number = COALESCE(?1, track_number),
                         disc_number = COALESCE(?2, disc_number),
                         extra_meta_json = ?3
                     WHERE id = ?4",
                    params![track_num, disc_num, extra_json, fid],
                )?;
            }
            if !item_genres.is_empty() || item_year.is_some() {
                let existing_genres: String = tx
                    .query_row(
                        "SELECT genres_json FROM media_items WHERE id = ?1",
                        params![media_item_id],
                        |r| r.get(0),
                    )
                    .unwrap_or_else(|_| "[]".into());
                let mut merged: Vec<String> =
                    serde_json::from_str(&existing_genres).unwrap_or_default();
                let mut seen: HashSet<String> =
                    merged.iter().map(|s| s.to_lowercase()).collect();
                for g in item_genres {
                    let clean = g.trim();
                    if !clean.is_empty() && seen.insert(clean.to_lowercase()) {
                        merged.push(clean.to_string());
                    }
                }
                let merged_json = serde_json::to_string(&merged).unwrap_or_else(|_| "[]".into());
                tx.execute(
                    "UPDATE media_items
                     SET genres_json = ?1,
                         release_year = COALESCE(release_year, ?2),
                         updated_at = ?3
                     WHERE id = ?4",
                    params![merged_json, item_year, now, media_item_id],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// Returns IDs of music items that still have files with unparsed `extra_meta_json = '{}'`.
    pub fn list_untagged_music_items(&self, limit: usize) -> DbResult<Vec<String>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT m.id
                 FROM media_items m
                 WHERE m.kind = 'music'
                   AND EXISTS (
                       SELECT 1 FROM media_files f
                       WHERE f.media_item_id = m.id
                         AND f.availability = 'online'
                         AND (f.extra_meta_json IS NULL OR f.extra_meta_json = '' OR f.extra_meta_json = '{}')
                   )
                 ORDER BY m.sort_title ASC
                 LIMIT ?1",
            )?;
            let rows = stmt
                .query_map(params![limit as i64], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Aggregates music tracks across the library into distinct `(Artist, Album)` cards
    /// using parsed ID3/Vorbis/MP4 `extra_meta_json` (falling back to artist/folder name).
    pub fn list_music_albums_for_profile(
        &self,
        profile_id: &str,
        query: Option<&str>,
        genre: Option<&str>,
        sort: Option<&str>,
    ) -> DbResult<Vec<MusicAlbumSummary>> {
        self.with_read_conn(|conn| {
            let _pid = resolve_profile_id_conn(conn, Some(profile_id))?;
            let mut stmt = conn.prepare(
                "SELECT f.id, f.media_item_id, f.extra_meta_json, m.title, m.artist_or_author,
                        m.release_year, m.genres_json, m.updated_at
                 FROM media_files f
                 JOIN media_items m ON m.id = f.media_item_id
                 WHERE m.kind = 'music'
                 ORDER BY m.sort_title ASC, COALESCE(f.disc_number, 0) ASC,
                          COALESCE(f.track_number, 0) ASC, f.file_name ASC",
            )?;

            struct Acc {
                album: String,
                artist: String,
                media_item_id: String,
                cover_file_id: Option<String>,
                track_count: i64,
                year: Option<i64>,
                genres: BTreeMap<String, String>,
                updated_at: i64,
            }

            let mut groups: HashMap<String, Acc> = HashMap::new();
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            })?;

            for row in rows {
                let (fid, mid, extra_raw, item_title, artist_opt, item_year, item_genres_raw, updated_at) =
                    row?;
                let artist = artist_opt.unwrap_or_else(|| item_title.clone());
                let meta: serde_json::Value =
                    serde_json::from_str(&extra_raw).unwrap_or(serde_json::Value::Null);
                let album = meta
                    .get("album")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| format!("{artist} (Singles / Ohne Album)"));
                let track_genre = meta
                    .get("genre")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let track_year = meta.get("year").and_then(|v| v.as_i64()).or(item_year);
                let has_cover = meta
                    .get("has_cover")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);

                let key = format!("{}::{}", mid, album.to_lowercase());
                let entry = groups.entry(key).or_insert_with(|| Acc {
                    album: album.clone(),
                    artist: artist.clone(),
                    media_item_id: mid.clone(),
                    cover_file_id: None,
                    track_count: 0,
                    year: track_year,
                    genres: BTreeMap::new(),
                    updated_at,
                });
                entry.track_count += 1;
                if entry.year.is_none() {
                    entry.year = track_year;
                }
                if has_cover || entry.cover_file_id.is_none() {
                    entry.cover_file_id = Some(fid.clone());
                }
                if let Some(g) = track_genre {
                    entry
                        .genres
                        .entry(g.to_lowercase())
                        .or_insert_with(|| g.to_string());
                } else if entry.genres.is_empty() {
                    let parsed_ig: Vec<String> =
                        serde_json::from_str(&item_genres_raw).unwrap_or_default();
                    for g in parsed_ig {
                        let clean = g.trim();
                        if !clean.is_empty() {
                            entry
                                .genres
                                .entry(clean.to_lowercase())
                                .or_insert_with(|| clean.to_string());
                        }
                    }
                }
            }

            let q_lower = query
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty());
            let genre_lower = genre
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty());

            let mut out: Vec<MusicAlbumSummary> = groups
                .into_iter()
                .filter_map(|(key, acc)| {
                    let genres_vec: Vec<String> = acc.genres.into_values().collect();
                    if let Some(ref gl) = genre_lower {
                        if !genres_vec.iter().any(|g| g.to_lowercase() == *gl) {
                            return None;
                        }
                    }
                    if let Some(ref ql) = q_lower {
                        let hit = acc.album.to_lowercase().contains(ql)
                            || acc.artist.to_lowercase().contains(ql)
                            || genres_vec.iter().any(|g| g.to_lowercase().contains(ql));
                        if !hit {
                            return None;
                        }
                    }
                    Some(MusicAlbumSummary {
                        key,
                        album: acc.album,
                        artist: acc.artist,
                        media_item_id: acc.media_item_id,
                        cover_file_id: acc.cover_file_id,
                        track_count: acc.track_count,
                        year: acc.year,
                        genres: genres_vec,
                        updated_at: acc.updated_at,
                    })
                })
                .collect();

            match sort.unwrap_or("album_asc") {
                "artist_asc" => out.sort_by(|a, b| {
                    a.artist
                        .to_lowercase()
                        .cmp(&b.artist.to_lowercase())
                        .then_with(|| a.album.to_lowercase().cmp(&b.album.to_lowercase()))
                }),
                "title_desc" => out.sort_by_key(|a| std::cmp::Reverse(a.album.to_lowercase())),
                "year_desc" => out.sort_by(|a, b| {
                    b.year
                        .unwrap_or(0)
                        .cmp(&a.year.unwrap_or(0))
                        .then_with(|| a.album.to_lowercase().cmp(&b.album.to_lowercase()))
                }),
                "episodes_desc" => out.sort_by(|a, b| {
                    b.track_count
                        .cmp(&a.track_count)
                        .then_with(|| a.album.to_lowercase().cmp(&b.album.to_lowercase()))
                }),
                "genre_asc" => out.sort_by(|a, b| {
                    let ga = a.genres.first().map(|s| s.to_lowercase()).unwrap_or_else(|| "zzz".into());
                    let gb = b.genres.first().map(|s| s.to_lowercase()).unwrap_or_else(|| "zzz".into());
                    ga.cmp(&gb)
                        .then_with(|| a.artist.to_lowercase().cmp(&b.artist.to_lowercase()))
                        .then_with(|| a.album.to_lowercase().cmp(&b.album.to_lowercase()))
                }),
                _ => out.sort_by(|a, b| {
                    a.album
                        .to_lowercase()
                        .cmp(&b.album.to_lowercase())
                        .then_with(|| a.artist.to_lowercase().cmp(&b.artist.to_lowercase()))
                }),
            }

            Ok(out)
        })
    }
}

fn load_segments_conn(conn: &rusqlite::Connection, media_file_id: &str) -> DbResult<Vec<MediaSegment>> {
    let mut stmt = conn.prepare(
        "SELECT id, media_file_id, segment_type, start_ms, end_ms, source, confidence, label
         FROM media_segments
         WHERE media_file_id = ?1
         ORDER BY start_ms ASC",
    )?;
    let rows = stmt
        .query_map(params![media_file_id], |r| {
            Ok(MediaSegment {
                id: r.get(0)?,
                media_file_id: r.get(1)?,
                segment_type: r.get(2)?,
                start_ms: r.get(3)?,
                end_ms: r.get(4)?,
                source: r.get(5)?,
                confidence: r.get(6)?,
                label: r.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_rect_detects_cinemascope_letterbox_in_16_9() {
        let r = compute_crop_rect(1920, 1080, 1920, 800, 0, 140);
        assert!(r.has_letterbox);
        assert!((r.recommended_scale - 1.35).abs() < 0.01);
    }

    #[test]
    fn crop_rect_ignores_tiny_edge_noise() {
        let r = compute_crop_rect(1920, 1080, 1916, 1068, 2, 6);
        assert!(!r.has_letterbox);
        assert_eq!(r.recommended_scale, 1.0);
    }
}
