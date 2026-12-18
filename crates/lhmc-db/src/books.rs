use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection};

use crate::models::{
    BookCatalogEntry, BookGroupDetail, BookGroupPart, BookGroupSummary, GroupedBookCatalogResponse,
    LinkedWatchlistBadge, MediaItemSummary,
};
use crate::profiles::enrich_profile_context_batch;
use crate::repo::load_media_summaries_by_ids;
use crate::{Database, DbError, DbResult};

#[derive(Debug, Clone)]
struct LightBookRow {
    id: String,
    title: String,
    sort_title: String,
    artist_or_author: Option<String>,
    genres_json: String,
    poster_path: Option<String>,
    has_online_files: bool,
    added_at: i64,
    updated_at: i64,
    file_name: Option<String>,
    extension: Option<String>,
    size_bytes: i64,
}

impl Database {
    /// Returns a fast, paginated, profile-scoped Book Catalog with automatic
    /// **Book Series** (`mode = "series"`) or **Author** (`mode = "author"`) grouping!
    #[allow(clippy::too_many_arguments)]
    pub fn list_grouped_books_for_profile(
        &self,
        profile_id: &str,
        mode: &str,
        q: Option<&str>,
        sort: Option<&str>,
        min_rating: Option<f64>,
        favorite_only: bool,
        include_offline: bool,
        limit: usize,
        offset: usize,
    ) -> DbResult<GroupedBookCatalogResponse> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let norm_mode = if mode.eq_ignore_ascii_case("author") {
            "author"
        } else {
            "series"
        };
        let lim = limit.clamp(1, 50_000);

        self.with_read_conn(|conn| {
            let all_rows = load_filtered_light_books(conn, &pid, include_offline)?;
            let total_books = all_rows.len();

            // Load active profile's ratings & favorites once (fast single scan) if needed for filtering/sorting
            let ratings_map = load_profile_book_ratings(conn, &pid)?;
            let (own_wl, linked_wl) = load_profile_book_watchlists(conn, &pid)?;

            let clusters = build_book_clusters(&all_rows, norm_mode);

            let mut claimed: Vec<bool> = vec![false; all_rows.len()];
            type BookSeriesEntry = (String, String, Option<String>, Vec<(usize, Option<i64>)>);
            let mut series_entries: Vec<BookSeriesEntry> = Vec::new();

            for (key, (title, mut members)) in clusters {
                if members.len() < 2 {
                    continue;
                }
                for &(idx, _) in &members {
                    claimed[idx] = true;
                }
                members.sort_by(|&(a, na), &(b, nb)| {
                    na.unwrap_or(i64::MAX)
                        .cmp(&nb.unwrap_or(i64::MAX))
                        .then_with(|| all_rows[a].sort_title.cmp(&all_rows[b].sort_title))
                });
                let author_hint = pick_group_author_hint(&all_rows, &members);
                series_entries.push((key, title, author_hint, members));
            }

            let q_low = q
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_lowercase());

            enum Candidate {
                Group {
                    key: String,
                    title: String,
                    sort_key: String,
                    author_hint: Option<String>,
                    members: Vec<(usize, Option<i64>)>,
                    avg_rating: Option<f64>,
                    max_added: i64,
                },
                Single {
                    idx: usize,
                    sort_key: String,
                    rating: Option<f64>,
                    added: i64,
                },
            }

            let mut candidates: Vec<Candidate> = Vec::new();
            let mut series_count = 0usize;

            for (key, title, author_hint, members) in series_entries {
                // Filter by search query (matches series title, author, OR any book title inside series!)
                if let Some(ref ql) = q_low {
                    let hit = title.to_lowercase().contains(ql)
                        || author_hint
                            .as_deref()
                            .map(|a| a.to_lowercase().contains(ql))
                            .unwrap_or(false)
                        || members.iter().any(|&(i, _)| {
                            all_rows[i].title.to_lowercase().contains(ql)
                                || all_rows[i]
                                    .artist_or_author
                                    .as_deref()
                                    .map(|a| a.to_lowercase().contains(ql))
                                    .unwrap_or(false)
                        });
                    if !hit {
                        continue;
                    }
                }

                let mut scores = Vec::new();
                let mut any_fav = false;
                let mut max_added = 0i64;
                for &(i, _) in &members {
                    let row = &all_rows[i];
                    if row.added_at > max_added {
                        max_added = row.added_at;
                    }
                    if let Some(&(sc, fav)) = ratings_map.get(&row.id) {
                        if let Some(s) = sc {
                            scores.push(s);
                        }
                        if fav {
                            any_fav = true;
                        }
                    }
                }
                let avg_rating = if !scores.is_empty() {
                    let avg = scores.iter().sum::<f64>() / (scores.len() as f64);
                    Some((avg * 10.0).round() / 10.0)
                } else {
                    None
                };

                if favorite_only && !any_fav {
                    continue;
                }
                if let Some(min_r) = min_rating {
                    if avg_rating.unwrap_or(0.0) < min_r {
                        continue;
                    }
                }

                series_count += 1;
                candidates.push(Candidate::Group {
                    sort_key: title.to_lowercase(),
                    key,
                    title,
                    author_hint,
                    members,
                    avg_rating,
                    max_added,
                });
            }

            for (idx, row) in all_rows.iter().enumerate() {
                if claimed[idx] {
                    continue;
                }
                if let Some(ref ql) = q_low {
                    let hit = row.title.to_lowercase().contains(ql)
                        || row
                            .artist_or_author
                            .as_deref()
                            .map(|a| a.to_lowercase().contains(ql))
                            .unwrap_or(false)
                        || row
                            .file_name
                            .as_deref()
                            .map(|f| f.to_lowercase().contains(ql))
                            .unwrap_or(false);
                    if !hit {
                        continue;
                    }
                }
                let (sc, fav) = ratings_map.get(&row.id).copied().unwrap_or((None, false));
                if favorite_only && !fav {
                    continue;
                }
                if let Some(min_r) = min_rating {
                    if sc.unwrap_or(0.0) < min_r {
                        continue;
                    }
                }
                candidates.push(Candidate::Single {
                    idx,
                    sort_key: row.sort_title.to_lowercase(),
                    rating: sc,
                    added: row.added_at,
                });
            }

            // Sort combined Book Series + Standalone Books cleanly!
            // Default for books: show multi-book series cleanly sorted (or by user's selected sort mode)
            let sort_mode = sort.unwrap_or("default");
            candidates.sort_by(|a, b| {
                let count_of = |c: &Candidate| match c {
                    Candidate::Group { members, .. } => members.len(),
                    Candidate::Single { .. } => 1,
                };
                fn key_of(c: &Candidate) -> &str {
                    match c {
                        Candidate::Group { sort_key, .. } => sort_key.as_str(),
                        Candidate::Single { sort_key, .. } => sort_key.as_str(),
                    }
                }
                let rating_of = |c: &Candidate| match c {
                    Candidate::Group { avg_rating, .. } => avg_rating.unwrap_or(-1.0),
                    Candidate::Single { rating, .. } => rating.unwrap_or(-1.0),
                };
                let added_of = |c: &Candidate| match c {
                    Candidate::Group { max_added, .. } => *max_added,
                    Candidate::Single { added, .. } => *added,
                };
                let is_group = |c: &Candidate| matches!(c, Candidate::Group { .. });

                match sort_mode {
                    "title_asc" => key_of(a).cmp(key_of(b)),
                    "title_desc" => key_of(b).cmp(key_of(a)),
                    "episodes_desc" => count_of(b)
                        .cmp(&count_of(a))
                        .then_with(|| key_of(a).cmp(key_of(b))),
                    "rating_desc" => rating_of(b)
                        .partial_cmp(&rating_of(a))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| key_of(a).cmp(key_of(b))),
                    "added_desc" => added_of(b)
                        .cmp(&added_of(a))
                        .then_with(|| key_of(a).cmp(key_of(b))),
                    // Default: Put Book Series first (by band count / A-Z) so 14k+ books immediately look clean & organized!
                    _ => is_group(b)
                        .cmp(&is_group(a))
                        .then_with(|| count_of(b).cmp(&count_of(a)))
                        .then_with(|| key_of(a).cmp(key_of(b))),
                }
            });

            let total_entries = candidates.len();
            let page_slice: Vec<Candidate> =
                candidates.into_iter().skip(offset).take(lim).collect();

            // Batch-load full MediaItemSummary ONLY for standalone items on this page!
            let single_ids: Vec<String> = page_slice
                .iter()
                .filter_map(|c| match c {
                    Candidate::Single { idx, .. } => Some(all_rows[*idx].id.clone()),
                    _ => None,
                })
                .collect();
            let loaded_singles = load_media_summaries_by_ids(conn, &pid, &single_ids)?;
            let mut single_map: HashMap<String, MediaItemSummary> = loaded_singles
                .into_iter()
                .map(|m| (m.id.clone(), m))
                .collect();

            let mut entries = Vec::with_capacity(page_slice.len());
            for cand in page_slice {
                match cand {
                    Candidate::Group {
                        key,
                        title,
                        author_hint,
                        members,
                        avg_rating,
                        ..
                    } => {
                        let rep_idx = members
                            .iter()
                            .find(|&&(i, _)| all_rows[i].poster_path.is_some())
                            .map(|&(i, _)| i)
                            .unwrap_or(members[0].0);
                        let rep = &all_rows[rep_idx];
                        let has_online = members.iter().any(|&(i, _)| all_rows[i].has_online_files);
                        let in_my_wl = members.iter().any(|&(i, _)| own_wl.contains(&all_rows[i].id));
                        let mut badges: Vec<LinkedWatchlistBadge> = Vec::new();
                        for &(i, _) in &members {
                            if let Some(bs) = linked_wl.get(&all_rows[i].id) {
                                for b in bs {
                                    if !badges.iter().any(|x| x.playlist_id == b.playlist_id) {
                                        badges.push(b.clone());
                                    }
                                }
                            }
                        }
                        let sample_titles = members
                            .iter()
                            .take(3)
                            .map(|&(i, _)| all_rows[i].title.clone())
                            .collect();

                        entries.push(BookCatalogEntry::Group {
                            group: BookGroupSummary {
                                key,
                                mode: norm_mode.to_string(),
                                title,
                                author_hint,
                                book_count: members.len(),
                                poster_media_id: rep.id.clone(),
                                poster_updated_at: rep.updated_at,
                                has_online_files: has_online,
                                average_rating: avg_rating,
                                in_my_watchlist: in_my_wl,
                                linked_group_watchlists: badges,
                                sample_titles,
                            },
                        });
                    }
                    Candidate::Single { idx, .. } => {
                        if let Some(item) = single_map.remove(&all_rows[idx].id) {
                            entries.push(BookCatalogEntry::Item {
                                item: Box::new(item),
                            });
                        }
                    }
                }
            }

            Ok(GroupedBookCatalogResponse {
                mode: norm_mode.to_string(),
                total_books,
                total_entries,
                series_count,
                offset,
                limit: lim,
                entries,
            })
        })
    }

    /// Loads a paginated Book Series or Author Group Detail (fast even for 3,172 Jerry Cotton volumes!).
    pub fn get_book_group_detail_for_profile(
        &self,
        profile_id: &str,
        mode: &str,
        group_key: &str,
        q: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> DbResult<BookGroupDetail> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let norm_mode = if mode.eq_ignore_ascii_case("author") {
            "author"
        } else {
            "series"
        };
        let lim = limit.clamp(1, 10_000);

        self.with_read_conn(|conn| {
            let all_rows = load_filtered_light_books(conn, &pid, true)?;
            let mut clusters = build_book_clusters(&all_rows, norm_mode);
            let Some((title, mut members)) = clusters.remove(group_key) else {
                return Err(DbError::NotFound(format!("book group {norm_mode}:{group_key}")));
            };

            members.sort_by(|&(a, na), &(b, nb)| {
                na.unwrap_or(i64::MAX)
                    .cmp(&nb.unwrap_or(i64::MAX))
                    .then_with(|| all_rows[a].sort_title.cmp(&all_rows[b].sort_title))
            });

            let total_books = members.len();
            let author_hint = pick_group_author_hint(&all_rows, &members);
            let rep_idx = members
                .iter()
                .find(|&&(i, _)| all_rows[i].poster_path.is_some())
                .map(|&(i, _)| i)
                .unwrap_or(members[0].0);
            let rep = &all_rows[rep_idx];
            let all_item_ids: Vec<String> = members.iter().map(|&(i, _)| all_rows[i].id.clone()).collect();

            let q_low = q
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_lowercase());

            let filtered: Vec<(usize, Option<i64>)> = if let Some(ref ql) = q_low {
                members
                    .into_iter()
                    .filter(|&(i, num)| {
                        all_rows[i].title.to_lowercase().contains(ql)
                            || all_rows[i]
                                .artist_or_author
                                .as_deref()
                                .map(|a| a.to_lowercase().contains(ql))
                                .unwrap_or(false)
                            || num.map(|n| n.to_string().contains(ql)).unwrap_or(false)
                    })
                    .collect()
            } else {
                members
            };

            let filtered_books = filtered.len();
            let page: Vec<(usize, Option<i64>)> = filtered.into_iter().skip(offset).take(lim).collect();
            let page_ids: Vec<String> = page.iter().map(|&(i, _)| all_rows[i].id.clone()).collect();
            let mut summaries = load_media_summaries_by_ids(conn, &pid, &page_ids)?;
            enrich_profile_context_batch(conn, &pid, &mut summaries)?;
            let mut sum_map: HashMap<String, MediaItemSummary> =
                summaries.into_iter().map(|s| (s.id.clone(), s)).collect();

            let mut books = Vec::with_capacity(page.len());
            for (idx, num) in page {
                let row = &all_rows[idx];
                if let Some(item) = sum_map.remove(&row.id) {
                    books.push(BookGroupPart {
                        book_number: num,
                        item,
                        primary_file_name: row.file_name.clone(),
                        file_extension: row.extension.clone(),
                        file_size_bytes: row.size_bytes,
                    });
                }
            }

            Ok(BookGroupDetail {
                key: group_key.to_string(),
                mode: norm_mode.to_string(),
                title,
                author_hint,
                total_books,
                filtered_books,
                offset,
                limit: lim,
                poster_media_id: rep.id.clone(),
                poster_updated_at: rep.updated_at,
                books,
                all_item_ids,
            })
        })
    }
}

/// Annotates `kind == "book"` items with `(franchise_key = "book-series:<key>", franchise_title, franchise_count)`
/// so opening ANY single book also shows a 1-click "📚 Teil der Buchreihe: ..." banner!
impl Database {
    /// Returns a generation-cached map of `book_id -> (book-series:key, series_title, count)`
    /// so opening a book detail takes <1 ms instead of rescanning all 14,000+ books!
    pub(crate) fn get_book_series_membership_map(
        &self,
        conn: &Connection,
    ) -> DbResult<std::sync::Arc<crate::MembershipMap>> {
        let gen = self.data_generation();
        if let Ok(guard) = self.caches.read() {
            if let Some((cached_gen, ref map)) = guard.book_series_membership {
                if cached_gen == gen {
                    return Ok(std::sync::Arc::clone(map));
                }
            }
        }
        let all_books = load_all_light_books_raw(conn)?;
        let clusters = build_book_clusters(&all_books, "series");
        let mut by_id: HashMap<String, (String, String, i64)> = HashMap::new();
        for (key, (title, members)) in clusters {
            if members.len() < 2 {
                continue;
            }
            let cnt = members.len() as i64;
            let full_key = format!("book-series:{key}");
            for (idx, _) in members {
                by_id.insert(all_books[idx].id.clone(), (full_key.clone(), title.clone(), cnt));
            }
        }
        let arc = std::sync::Arc::new(by_id);
        if let Ok(mut guard) = self.caches.write() {
            guard.book_series_membership = Some((gen, std::sync::Arc::clone(&arc)));
        }
        Ok(arc)
    }
}

pub(crate) fn annotate_book_series_membership(
    db: &Database,
    conn: &Connection,
    items: &mut [MediaItemSummary],
) -> DbResult<()> {
    let book_targets: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind == "book")
        .map(|(idx, _)| idx)
        .collect();
    if book_targets.is_empty() {
        return Ok(());
    }

    let by_id = db.get_book_series_membership_map(conn)?;
    for pos in book_targets {
        if let Some((k, t, c)) = by_id.get(&items[pos].id) {
            items[pos].franchise_key = Some(k.clone());
            items[pos].franchise_title = Some(t.clone());
            items[pos].franchise_count = *c;
        }
    }
    Ok(())
}

// ============================================================================
// INTERNAL LOADERS & BOOK SERIES / AUTHOR CLASSIFIER
// ============================================================================

fn load_all_light_books_raw(conn: &Connection) -> DbResult<Vec<LightBookRow>> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.title, m.sort_title, m.artist_or_author, m.genres_json,
                m.poster_path, m.has_online_files, m.added_at, m.updated_at,
                (SELECT f.file_name FROM media_files f WHERE f.media_item_id = m.id LIMIT 1),
                (SELECT f.extension FROM media_files f WHERE f.media_item_id = m.id LIMIT 1),
                COALESCE((SELECT f.size_bytes FROM media_files f WHERE f.media_item_id = m.id LIMIT 1), 0)
         FROM media_items m
         WHERE m.kind = 'book'",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(LightBookRow {
                id: r.get(0)?,
                title: r.get(1)?,
                sort_title: r.get(2)?,
                artist_or_author: r.get(3)?,
                genres_json: r.get(4)?,
                poster_path: r.get(5)?,
                has_online_files: r.get::<_, i64>(6)? != 0,
                added_at: r.get(7)?,
                updated_at: r.get(8)?,
                file_name: r.get(9)?,
                extension: r.get(10)?,
                size_bytes: r.get(11)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn load_filtered_light_books(
    conn: &Connection,
    profile_id: &str,
    include_offline: bool,
) -> DbResult<Vec<LightBookRow>> {
    let mut rows = load_all_light_books_raw(conn)?;
    if !include_offline {
        rows.retain(|r| r.has_online_files);
    }

    // Apply Kids parental policy cleanly!
    let kids_row: Option<(i64, String, String, String)> = conn
        .query_row(
            "SELECT is_kids, kids_mode_policy, kids_allowed_kinds_json, kids_blocked_genres_json
             FROM profiles WHERE id = ?1",
            params![profile_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok();
    let Some((is_kids, policy, kinds_json, genres_json)) = kids_row else {
        return Ok(rows);
    };
    if is_kids == 0 {
        return Ok(rows);
    }

    let allowed_kinds: Vec<String> = serde_json::from_str(&kinds_json).unwrap_or_default();
    if !allowed_kinds.iter().any(|k| k == "book") {
        return Ok(Vec::new());
    }
    let blocked_genres: Vec<String> = serde_json::from_str::<Vec<String>>(&genres_json)
        .unwrap_or_default()
        .into_iter()
        .map(|g| g.to_lowercase())
        .collect();

    let mut rstmt =
        conn.prepare("SELECT media_item_id, rule FROM kids_item_rules WHERE profile_id = ?1")?;
    let mut allowed_ids = HashSet::new();
    let mut blocked_ids = HashSet::new();
    for r in rstmt.query_map(params![profile_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })? {
        let (mid, rule) = r?;
        if rule == "allow" {
            allowed_ids.insert(mid);
        } else {
            blocked_ids.insert(mid);
        }
    }

    if policy == "allowlist" {
        rows.retain(|r| allowed_ids.contains(&r.id));
    } else {
        rows.retain(|r| {
            if blocked_ids.contains(&r.id) {
                return false;
            }
            if allowed_ids.contains(&r.id) {
                return true;
            }
            let gs: Vec<String> = serde_json::from_str(&r.genres_json).unwrap_or_default();
            !gs.iter()
                .any(|g| blocked_genres.iter().any(|bg| g.to_lowercase().contains(bg)))
        });
    }
    Ok(rows)
}

fn load_profile_book_ratings(
    conn: &Connection,
    profile_id: &str,
) -> DbResult<HashMap<String, (Option<f64>, bool)>> {
    let mut stmt = conn.prepare(
        "SELECT ur.media_item_id, ur.score_10, ur.is_favorite
         FROM user_ratings ur
         JOIN media_items m ON m.id = ur.media_item_id
         WHERE ur.profile_id = ?1 AND m.kind = 'book'",
    )?;
    let mut out = HashMap::new();
    for r in stmt.query_map(params![profile_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<f64>>(1)?,
            row.get::<_, i64>(2)? != 0,
        ))
    })? {
        let (id, sc, fav) = r?;
        out.insert(id, (sc, fav));
    }
    Ok(out)
}

type ProfileBookWatchlists = (HashSet<String>, HashMap<String, Vec<LinkedWatchlistBadge>>);
type BookClusterMap = HashMap<String, (String, Vec<(usize, Option<i64>)>)>;
type RawBookClusterMap = HashMap<String, (HashMap<String, usize>, Vec<(usize, Option<i64>)>)>;

fn load_profile_book_watchlists(
    conn: &Connection,
    profile_id: &str,
) -> DbResult<ProfileBookWatchlists> {
    let mut own = HashSet::new();
    {
        let mut st = conn.prepare(
            "SELECT pi.media_item_id
             FROM playlists pl
             JOIN playlist_items pi ON pi.playlist_id = pl.id
             WHERE pl.profile_id = ?1 AND pl.is_watchlist = 1",
        )?;
        for r in st.query_map(params![profile_id], |r| r.get::<_, String>(0))? {
            own.insert(r?);
        }
    }
    let mut linked: HashMap<String, Vec<LinkedWatchlistBadge>> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT pi.media_item_id, p.id, p.name, p.avatar_key, p.avatar_color, pl.id, pl.name
             FROM profile_members pm
             JOIN profiles p ON p.id = pm.group_profile_id
             JOIN playlists pl ON pl.profile_id = p.id
             JOIN playlist_items pi ON pi.playlist_id = pl.id
             WHERE pm.member_profile_id = ?1",
        )?;
        for r in st.query_map(params![profile_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                LinkedWatchlistBadge {
                    profile_id: r.get(1)?,
                    profile_name: r.get(2)?,
                    avatar_key: r.get(3)?,
                    avatar_color: r.get(4)?,
                    playlist_id: r.get(5)?,
                    playlist_name: r.get(6)?,
                },
            ))
        })? {
            let (mid, b) = r?;
            linked.entry(mid).or_default().push(b);
        }
    }
    Ok((own, linked))
}

fn build_book_clusters(rows: &[LightBookRow], mode: &str) -> BookClusterMap {
    // key -> (display_name_counts, members)
    let mut raw: RawBookClusterMap = HashMap::new();

    for (idx, row) in rows.iter().enumerate() {
        let extracted = if mode == "author" {
            classify_book_author(row)
        } else {
            classify_book_series(row)
        };
        if let Some((key, display, num)) = extracted {
            let entry = raw
                .entry(key)
                .or_insert_with(|| (HashMap::new(), Vec::new()));
            *entry.0.entry(display).or_insert(0) += 1;
            entry.1.push((idx, num));
        }
    }

    raw.into_iter()
        .map(|(k, (name_counts, members))| {
            let best_name = name_counts
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.len().cmp(&a.0.len())))
                .map(|(n, _)| n)
                .unwrap_or_else(|| k.clone());
            (k, (best_name, members))
        })
        .collect()
}

fn classify_book_author(row: &LightBookRow) -> Option<(String, String, Option<i64>)> {
    let raw = row.artist_or_author.as_deref()?.trim();
    if raw.len() < 3 {
        return None;
    }
    let low = raw.to_lowercase();
    if matches!(
        low.as_str(),
        "anonymous" | "unknown" | "unbekannt" | "diverse" | "verschiedene" | "v.a." | "va"
    ) {
        return None;
    }
    // Reject obvious broken EPUB author tags that are actually book titles starting with numbers
    if raw.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        return None;
    }
    // Normalize "Christie, Agatha" -> "Agatha Christie" so both spellings merge into one group!
    let normalized = if let Some((last, first)) = raw.split_once(',') {
        let l = last.trim();
        let f = first.trim();
        if !l.is_empty() && !f.is_empty() && !f.contains(',') {
            format!("{f} {l}")
        } else {
            raw.to_string()
        }
    } else {
        raw.to_string()
    };
    let key = slug(&normalized);
    if key.len() < 3 {
        return None;
    }
    let num = extract_any_book_number(&row.title, row.file_name.as_deref().unwrap_or(""));
    Some((key, normalized, num))
}

fn classify_book_series(row: &LightBookRow) -> Option<(String, String, Option<i64>)> {
    let fn_stem = strip_book_ext(row.file_name.as_deref().unwrap_or(""));
    let fn_low = fn_stem.to_lowercase();
    let title_low = row.title.to_lowercase();
    let author_low = row
        .artist_or_author
        .as_deref()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    // 1. High-volume & multi-author German/English pulp/detective series detected unambiguously
    if fn_low.starts_with("jerry cotton") || author_low == "jerry cotton" {
        let num = extract_any_book_number(&row.title, &fn_stem);
        if fn_low.contains("reloaded") || title_low.contains("reloaded") {
            return Some(("cotton-reloaded".into(), "Cotton Reloaded".into(), num));
        }
        return Some(("jerry-cotton".into(), "Jerry Cotton".into(), num));
    }
    if fn_low.contains("cotton reloaded") || title_low.contains("cotton reloaded") {
        let num = extract_any_book_number(&row.title, &fn_stem);
        return Some(("cotton-reloaded".into(), "Cotton Reloaded".into(), num));
    }
    if title_low.contains("new york detectives")
        || title_low.contains("new york detektives")
        || title_low.starts_with("n.y.d.")
        || title_low.starts_with("n. y. d.")
        || fn_low.starts_with("n.y.d.")
    {
        let num = extract_any_book_number(&row.title, &fn_stem);
        return Some((
            "nyd-new-york-detectives".into(),
            "N.Y.D. – New York Detectives".into(),
            num,
        ));
    }

    // 2. Structured series patterns across Title & Filename (after stripping leading "Lastname, Firstname - ")
    let stripped_fn = strip_leading_author_prefix(&fn_stem);
    let candidates = [row.title.trim(), stripped_fn.as_str(), fn_stem.as_str()];

    for src in candidates {
        if let Some((pref, num)) = parse_series_prefix_and_num(src) {
            let clean_pref = pref
                .trim_matches(|c: char| matches!(c, ' ' | '-' | ':' | ',' | '–' | '—' | '(' | ')'))
                .trim();
            if clean_pref.len() < 3 {
                continue;
            }
            if is_probable_author_comma_name(clean_pref) {
                continue;
            }
            let key = slug(clean_pref);
            if key.len() < 3
                || matches!(
                    key.as_str(),
                    "band" | "buch" | "teil" | "folge" | "roman" | "krimi" | "edition"
                )
            {
                continue;
            }
            return Some((key, clean_pref.to_string(), Some(num)));
        }
    }

    None
}

fn parse_series_prefix_and_num(src: &str) -> Option<(&str, i64)> {
    // Pattern 1: "<Series>[:-, ] (Band|Buch|Teil|Folge|Nr.|Vol.) <NUM>"
    let low = src.to_lowercase();
    for marker in [
        " band ",
        ": band ",
        "- band ",
        ", band ",
        "(band ",
        " buch ",
        "(buch ",
        " teil ",
        "(teil ",
        " folge ",
        " nr. ",
        " nr ",
        " vol. ",
        " vol ",
    ] {
        if let Some(pos) = low.find(marker) {
            let pref = src[..pos].trim_end_matches([' ', '-', ':', ',', '(']);
            let after = src[pos + marker.len()..].trim_start();
            if let Some(num) = parse_leading_book_num(after) {
                if pref.len() >= 3 {
                    return Some((pref, num));
                }
            }
        }
    }

    // Pattern 2: "<Series> - 001 - <BookTitle>" OR "<Series> 01 - <BookTitle>" OR "<Series> 01: <BookTitle>"
    // Scan whitespace-delimited tokens for a 1..4-digit number followed by `-` or `:` separator!
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let end = i;
            let num_len = end - start;
            if (1..=4).contains(&num_len) && start >= 4 {
                let prev_ch = src[..start].chars().last().unwrap_or(' ');
                if prev_ch == ' ' || prev_ch == '-' {
                    if let Ok(num) = src[start..end].parse::<i64>() {
                        if num > 0 && !(1900..=2035).contains(&num) {
                            let rest = src[end..].trim_start();
                            let is_end = rest.is_empty();
                            let is_sep = rest.starts_with('-')
                                || rest.starts_with(':')
                                || rest.starts_with('–');
                            if is_sep || (is_end && src[..start].trim_end().ends_with('-')) {
                                let pref = src[..start].trim_end_matches([' ', '-', '–', ':']);
                                if pref.len() >= 3 {
                                    return Some((pref, num));
                                }
                            }
                        }
                    }
                }
            }
        } else {
            i += 1;
        }
    }

    None
}

fn parse_leading_book_num(s: &str) -> Option<i64> {
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if (1..=4).contains(&digits.len()) {
        if let Ok(n) = digits.parse::<i64>() {
            if n > 0 && !(1900..=2035).contains(&n) {
                return Some(n);
            }
        }
    }
    None
}

fn extract_any_book_number(title: &str, fname: &str) -> Option<i64> {
    for src in [title, fname] {
        // Leading "0207 - ..."
        let trimmed = src.trim();
        if let Some((left, _)) = trimmed.split_once(" - ") {
            if let Ok(n) = left.trim().parse::<i64>() {
                if n > 0 && !(1900..=2035).contains(&n) {
                    return Some(n);
                }
            }
        }
        if let Some((_, n)) = parse_series_prefix_and_num(trimmed) {
            return Some(n);
        }
    }
    None
}

fn strip_book_ext(fname: &str) -> String {
    let lower = fname.to_lowercase();
    for ext in [".epub", ".pdf", ".mobi", ".azw3", ".cbz", ".cbr"] {
        if lower.ends_with(ext) {
            return fname[..fname.len() - ext.len()].trim().to_string();
        }
    }
    fname.trim().to_string()
}

fn strip_leading_author_prefix(stem: &str) -> String {
    if let Some((left, right)) = stem.split_once(" - ") {
        if is_probable_author_comma_name(left.trim()) && right.trim().len() >= 3 {
            return right.trim().to_string();
        }
    }
    stem.to_string()
}

fn is_probable_author_comma_name(s: &str) -> bool {
    let Some((left, right)) = s.split_once(',') else {
        return false;
    };
    let l = left.trim();
    let r = right.trim();
    if l.is_empty() || r.is_empty() || r.contains(',') || l.len() > 32 || r.len() > 32 {
        return false;
    }
    let ok_chars = |part: &str| {
        part.chars()
            .all(|c| c.is_alphabetic() || matches!(c, ' ' | '.' | '-' | '\''))
    };
    ok_chars(l) && ok_chars(r)
}

fn pick_group_author_hint(
    rows: &[LightBookRow],
    members: &[(usize, Option<i64>)],
) -> Option<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for &(i, _) in members {
        if let Some(ref a) = rows[i].artist_or_author {
            let t = a.trim();
            if t.len() >= 3 && !t.eq_ignore_ascii_case("anonymous") {
                *counts.entry(t).or_insert(0) += 1;
            }
        }
    }
    if counts.is_empty() {
        return None;
    }
    if counts.len() > 3 {
        let top = counts.iter().max_by_key(|(_, c)| *c).map(|(k, _)| *k)?;
        return Some(format!("{top} u. a. ({} Autoren)", counts.len()));
    }
    counts.into_iter().max_by_key(|(_, c)| *c).map(|(k, _)| k.to_string())
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in s.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}
