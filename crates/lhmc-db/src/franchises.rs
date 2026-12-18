use std::collections::{BTreeSet, HashMap};

use rusqlite::Connection;

use crate::models::{FranchiseDetail, FranchiseSummary, LinkedWatchlistBadge, MediaItemSummary};
use crate::profiles::{enrich_profile_context_batch, filter_summaries_for_kids_conn};
use crate::repo::load_all_video_summaries_base;
use crate::{Database, DbError, DbResult};

/// Well-known franchise prefixes so multi-part movies, series & anime (even without subfolders)
/// automatically group together like Crunchyroll / Plex Collections (Harry Potter, Asterix,
/// Herr der Ringe, Ice Age, Cowboy Bebop, Stargate, The Walking Dead, Dragonball, etc.)!
const KNOWN_FRANCHISES: &[(&str, &str)] = &[
    ("harry potter", "Harry Potter"),
    ("phantastische tierwesen", "Phantastische Tierwesen"),
    ("der herr der ringe", "Der Herr Der Ringe"),
    ("herr der ringe", "Der Herr Der Ringe"),
    ("der hobbit", "Der Hobbit"),
    ("star wars", "Star Wars"),
    ("star trek", "Star Trek"),
    ("asterix", "Asterix"),
    ("ice age", "Ice Age"),
    ("cowboy bebop", "Cowboy Bebop"),
    ("dragonball", "Dragon Ball"),
    ("dragon ball", "Dragon Ball"),
    ("neon genesis evangelion", "Neon Genesis Evangelion"),
    ("evangelion", "Neon Genesis Evangelion"),
    ("stargate", "Stargate"),
    ("fear the walking dead", "The Walking Dead"),
    ("the walking dead", "The Walking Dead"),
    ("the purge", "The Purge"),
    ("pirates of the caribbean", "Pirates of the Caribbean"),
    ("fluch der karibik", "Pirates of the Caribbean"),
    ("matrix", "The Matrix"),
    ("animatrix", "The Matrix"),
    ("the matrix", "The Matrix"),
    ("terminator", "Terminator"),
    ("final destination", "Final Destination"),
    ("stirb langsam", "Stirb Langsam"),
    ("die tribute von panem", "Die Tribute von Panem"),
    ("underworld", "Underworld"),
    ("resident evil", "Resident Evil"),
    ("mission impossible", "Mission: Impossible"),
    ("men in black", "Men in Black"),
    ("insidious", "Insidious"),
    ("avengers", "Avengers"),
    ("tanz der teufel", "Tanz der Teufel"),
    ("zurück in die zukunft", "Zurück in die Zukunft"),
    ("shrek", "Shrek"),
    ("toy story", "Toy Story"),
    ("madagascar", "Madagascar"),
    ("kung fu panda", "Kung Fu Panda"),
    ("drachenzähmen leicht gemacht", "Drachenzähmen leicht gemacht"),
    ("ich einfach unverbesserlich", "Ich – Einfach unverbesserlich"),
    ("john wick", "John Wick"),
    ("fast and furious", "Fast & Furious"),
    ("fast & furious", "Fast & Furious"),
    ("jurassic park", "Jurassic Park / World"),
    ("jurassic world", "Jurassic Park / World"),
    ("indiana jones", "Indiana Jones"),
    ("james bond", "James Bond"),
    ("batman", "Batman"),
    ("spider man", "Spider-Man"),
    ("spider-man", "Spider-Man"),
    ("x-men", "X-Men"),
    ("x men", "X-Men"),
    ("riddick", "Riddick"),
    ("jump street", "Jump Street"),
    ("eberhofer", "Eberhofer Krimis"),
    ("fullmetal alchemist", "Fullmetal Alchemist"),
    ("hunter x hunter", "Hunter x Hunter"),
    ("one piece", "One Piece"),
    ("naruto", "Naruto"),
    ("attack on titan", "Attack on Titan"),
    ("ghost in the shell", "Ghost in the Shell"),
    ("detektiv conan", "Detektiv Conan"),
    ("shin chan", "Shin Chan"),
    ("shinchan", "Shin Chan"),
    ("rambo", "Rambo"),
    ("rocky", "Rocky"),
    ("scream", "Scream"),
    ("saw", "Saw"),
    ("alien", "Alien"),
    ("predator", "Predator"),
    ("new kids", "New Kids"),
];

impl Database {
    /// Lists all auto-detected Crunchyroll-style Franchises / Series-Collections (`>= 2` parts)
    /// across Movies, Series & Anime, enriched with the active profile's ratings & watchlists!
    pub fn list_franchises_for_profile(
        &self,
        profile_id: &str,
        kind_filter: Option<&str>,
    ) -> DbResult<Vec<FranchiseSummary>> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        self.with_read_conn(|conn| {
            let base_all = load_all_video_summaries_base(conn)?;
            let mut all_items = filter_summaries_for_kids_conn(conn, &pid, base_all)?;
            let clusters = build_franchise_clusters(&all_items);

            // Collect only items belonging to multi-item franchises (and matching kind_filter if provided)
            let mut active_keys: Vec<String> = Vec::new();
            let mut needed_indices: Vec<usize> = Vec::new();
            for (key, (_title, idxs)) in &clusters {
                if idxs.len() < 2 {
                    continue;
                }
                if let Some(kf) = kind_filter {
                    if !idxs.iter().any(|&i| all_items[i].kind == kf) {
                        continue;
                    }
                }
                active_keys.push(key.clone());
                needed_indices.extend(idxs.iter().copied());
            }

            // Enrich only the clustered items with active profile context (fast!)
            let mut subset: Vec<MediaItemSummary> =
                needed_indices.iter().map(|&i| all_items[i].clone()).collect();
            enrich_profile_context_batch(conn, &pid, &mut subset)?;
            for (pos, &orig_idx) in needed_indices.iter().enumerate() {
                all_items[orig_idx] = subset[pos].clone();
            }

            let mut franchises = Vec::new();
            for key in active_keys {
                let Some((title, mut idxs)) = clusters.get(&key).cloned() else {
                    continue;
                };
                idxs.sort_by(|&a, &b| compare_franchise_order(&all_items[a], &all_items[b]));

                let items: Vec<MediaItemSummary> = idxs.iter().map(|&i| all_items[i].clone()).collect();
                let mut kind_set = BTreeSet::new();
                for it in &items {
                    kind_set.insert(it.kind.clone());
                }
                let kinds: Vec<String> = kind_set.into_iter().collect();
                let primary_kind = pick_primary_kind(&items);

                // Pick representative poster/backdrop (prefer main feature/series over Extras!)
                let main_item = items
                    .iter()
                    .find(|i| !is_extra_title(&i.title) && i.poster_path.is_some())
                    .or_else(|| items.iter().find(|i| !is_extra_title(&i.title)))
                    .unwrap_or(&items[0]);
                let backdrop_item = items
                    .iter()
                    .find(|i| !is_extra_title(&i.title) && i.backdrop_path.is_some());

                let years: Vec<i64> = items
                    .iter()
                    .filter(|i| !is_extra_title(&i.title))
                    .filter_map(|i| i.release_year)
                    .collect();
                let year_start = years.iter().copied().min();
                let year_end = years.iter().copied().max();
                let total_episodes: i64 = items.iter().map(|i| i.episode_count).sum();
                let has_online_files = items.iter().any(|i| i.has_online_files);

                let ratings: Vec<f64> = items
                    .iter()
                    .filter_map(|i| i.rating.as_ref().and_then(|r| r.score_10))
                    .collect();
                let average_rating = if !ratings.is_empty() {
                    let avg = ratings.iter().sum::<f64>() / (ratings.len() as f64);
                    Some((avg * 10.0).round() / 10.0)
                } else {
                    None
                };

                let in_my_watchlist = items.iter().any(|i| i.in_my_watchlist);
                let mut linked_badges: Vec<LinkedWatchlistBadge> = Vec::new();
                for it in &items {
                    for b in &it.linked_group_watchlists {
                        if !linked_badges.iter().any(|x| x.playlist_id == b.playlist_id) {
                            linked_badges.push(b.clone());
                        }
                    }
                }

                franchises.push(FranchiseSummary {
                    key,
                    title,
                    primary_kind,
                    kinds,
                    item_count: items.len(),
                    total_episodes,
                    year_start,
                    year_end,
                    poster_media_id: main_item.id.clone(),
                    poster_updated_at: main_item.updated_at,
                    backdrop_media_id: backdrop_item.map(|b| b.id.clone()),
                    has_online_files,
                    average_rating,
                    in_my_watchlist,
                    linked_group_watchlists: linked_badges,
                    items,
                });
            }

            franchises.sort_by(|a, b| {
                b.item_count
                    .cmp(&a.item_count)
                    .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            });
            Ok(franchises)
        })
    }

    /// Loads full Crunchyroll-style Franchise Detail with EVERY movie, series & season in exact watch order!
    pub fn get_franchise_detail_for_profile(
        &self,
        profile_id: &str,
        franchise_key: &str,
    ) -> DbResult<FranchiseDetail> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let franchises = self.list_franchises_for_profile(&pid, None)?;
        let Some(f) = franchises.into_iter().find(|x| x.key == franchise_key) else {
            return Err(DbError::NotFound(format!("franchise {franchise_key}")));
        };

        let mut parts = Vec::with_capacity(f.items.len());
        for item in &f.items {
            if let Ok(detail) = self.get_media_detail_for_profile(&pid, &item.id) {
                parts.push(detail);
            }
        }

        Ok(FranchiseDetail {
            key: f.key,
            title: f.title,
            kinds: f.kinds,
            poster_media_id: f.poster_media_id,
            poster_updated_at: f.poster_updated_at,
            backdrop_media_id: f.backdrop_media_id,
            parts,
        })
    }
}

impl Database {
    /// Returns a generation-cached map of `media_id -> (franchise_key, franchise_title, part_count)`.
    /// Eliminates 8× redundant full video scans per `/api/v1/home` request!
    pub(crate) fn get_franchise_membership_map(
        &self,
        conn: &Connection,
    ) -> DbResult<std::sync::Arc<crate::MembershipMap>> {
        let gen = self.data_generation();
        if let Ok(guard) = self.caches.read() {
            if let Some((cached_gen, ref map)) = guard.franchise_membership {
                if cached_gen == gen {
                    return Ok(std::sync::Arc::clone(map));
                }
            }
        }
        let all_items = load_all_video_summaries_base(conn)?;
        let clusters = build_franchise_clusters(&all_items);

        let mut by_media_id: HashMap<String, (String, String, i64)> = HashMap::new();
        for (key, (title, idxs)) in clusters {
            if idxs.len() < 2 {
                continue;
            }
            let cnt = idxs.len() as i64;
            for idx in idxs {
                by_media_id.insert(
                    all_items[idx].id.clone(),
                    (key.clone(), title.clone(), cnt),
                );
            }
        }
        let arc = std::sync::Arc::new(by_media_id);
        if let Ok(mut guard) = self.caches.write() {
            guard.franchise_membership = Some((gen, std::sync::Arc::clone(&arc)));
        }
        Ok(arc)
    }
}

/// Annotates a slice of `MediaItemSummary` items with `(franchise_key, franchise_title, franchise_count)`
/// for every movie/series/anime belonging to a multi-part franchise (`>= 2` parts), backed by generation cache.
pub(crate) fn annotate_franchise_membership(
    db: &Database,
    conn: &Connection,
    items: &mut [MediaItemSummary],
) -> DbResult<()> {
    let has_video_kind = items
        .iter()
        .any(|i| matches!(i.kind.as_str(), "movie" | "series" | "anime"));
    if !has_video_kind {
        return Ok(());
    }

    let by_media_id = db.get_franchise_membership_map(conn)?;
    for item in items.iter_mut() {
        if let Some((k, t, c)) = by_media_id.get(&item.id) {
            item.franchise_key = Some(k.clone());
            item.franchise_title = Some(t.clone());
            item.franchise_count = *c;
        }
    }
    Ok(())
}

/// Uncached fallback variant for connection-only helpers (e.g. playlist loaders).
pub(crate) fn annotate_franchise_membership_conn(
    conn: &Connection,
    items: &mut [MediaItemSummary],
) -> DbResult<()> {
    let has_video_kind = items
        .iter()
        .any(|i| matches!(i.kind.as_str(), "movie" | "series" | "anime"));
    if !has_video_kind {
        return Ok(());
    }
    let all_items = load_all_video_summaries_base(conn)?;
    let clusters = build_franchise_clusters(&all_items);
    let mut by_media_id: HashMap<String, (String, String, i64)> = HashMap::new();
    for (key, (title, idxs)) in clusters {
        if idxs.len() < 2 {
            continue;
        }
        let cnt = idxs.len() as i64;
        for idx in idxs {
            by_media_id.insert(all_items[idx].id.clone(), (key.clone(), title.clone(), cnt));
        }
    }
    for item in items.iter_mut() {
        if let Some((k, t, c)) = by_media_id.get(&item.id) {
            item.franchise_key = Some(k.clone());
            item.franchise_title = Some(t.clone());
            item.franchise_count = *c;
        }
    }
    Ok(())
}

fn build_franchise_clusters(items: &[MediaItemSummary]) -> HashMap<String, (String, Vec<usize>)> {
    let mut map: HashMap<String, (String, Vec<usize>)> = HashMap::new();

    // Pre-collect normalized explicit collection keys so standalone series/movies matching a
    // collection folder (e.g. `Cowboy bebop` Anime + `Cowboy bebop` Movie folder; `The Purge` Series + Movies)
    // automatically join the SAME franchise!
    let mut known_col_keys: HashMap<String, String> = HashMap::new();
    for it in items {
        if let Some(ref col) = it.collection_name {
            if let Some((k, display)) = normalize_collection_name(col) {
                known_col_keys.entry(k).or_insert(display);
            }
        }
    }

    for (idx, it) in items.iter().enumerate() {
        if let Some((key, title)) = classify_item_franchise(it, &known_col_keys) {
            let entry = map.entry(key).or_insert_with(|| (title, Vec::new()));
            entry.1.push(idx);
        }
    }

    // Second pass: automatic sequel clustering for unclustered items sharing a clean base title
    // (e.g. `Deadpool` + `Deadpool 2`, `Kill Bill` + `Kill Bill 2`, `Sherlock Holmes` + `Sherlock Holmes 2`)
    let mut claimed: HashMap<usize, bool> = HashMap::new();
    for (_, idxs) in map.values() {
        if idxs.len() >= 2 {
            for &i in idxs {
                claimed.insert(i, true);
            }
        }
    }

    let mut auto_groups: HashMap<String, (String, Vec<usize>)> = HashMap::new();
    for (idx, it) in items.iter().enumerate() {
        if claimed.contains_key(&idx) {
            continue;
        }
        if let Some((base_key, base_title)) = extract_sequel_base(&it.title) {
            let entry = auto_groups
                .entry(base_key)
                .or_insert_with(|| (base_title, Vec::new()));
            entry.1.push(idx);
        }
    }

    for (k, (t, idxs)) in auto_groups {
        if idxs.len() >= 2 {
            let entry = map.entry(k).or_insert_with(|| (t, Vec::new()));
            for i in idxs {
                if !entry.1.contains(&i) {
                    entry.1.push(i);
                }
            }
        }
    }

    map
}

fn classify_item_franchise(
    item: &MediaItemSummary,
    known_col_keys: &HashMap<String, String>,
) -> Option<(String, String)> {
    let title_low = normalize_for_match(&item.title);
    let col_low = item
        .collection_name
        .as_deref()
        .map(normalize_for_match)
        .unwrap_or_default();

    // 1. Known franchise prefix match (handles German + English + cross-kind series/movies seamlessly)
    for &(prefix, display) in KNOWN_FRANCHISES {
        if matches_franchise_prefix(&title_low, prefix)
            || (!col_low.is_empty() && matches_franchise_prefix(&col_low, prefix))
        {
            return Some((slug(display), display.to_string()));
        }
    }

    // 2. Explicit folder collection_name (from `D:\Filme\<Franchise>\...`)
    if let Some(ref col) = item.collection_name {
        if let Some((k, display)) = normalize_collection_name(col) {
            return Some((k, display));
        }
    }

    // 3. Standalone Series/Anime whose title matches an existing Movie collection_name (e.g. `The Purge`, `Cowboy bebop`)
    let title_slug = slug(&item.title);
    if let Some(display) = known_col_keys.get(&title_slug) {
        return Some((title_slug, display.clone()));
    }

    None
}

fn matches_franchise_prefix(haystack: &str, prefix: &str) -> bool {
    if haystack == prefix {
        return true;
    }
    // Strip leading part numbers like "1 harry potter..."
    let trimmed = haystack
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '-' || c == '.');
    if trimmed == prefix {
        return true;
    }
    for s in [haystack, trimmed] {
        if let Some(rest) = s.strip_prefix(prefix) {
            if rest.is_empty()
                || rest.starts_with(' ')
                || rest.starts_with('-')
                || rest.starts_with(':')
                || rest.starts_with('\'')
            {
                return true;
            }
        }
    }
    false
}

fn normalize_collection_name(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.len() < 2 {
        return None;
    }
    // Strip accidental trailing single-digit sequel number on collection folder (e.g. "Final Destination 5" -> "Final Destination")
    let mut clean = trimmed.to_string();
    let parts: Vec<&str> = clean.split_whitespace().collect();
    if parts.len() >= 2 {
        if let Some(last) = parts.last() {
            if last.len() == 1 && last.chars().all(|c| c.is_ascii_digit()) {
                clean = parts[..parts.len() - 1].join(" ");
            }
        }
    }
    let key = slug(&clean);
    if key.len() < 2 {
        return None;
    }
    Some((key, clean))
}

fn extract_sequel_base(title: &str) -> Option<(String, String)> {
    let mut s = title.trim().to_string();
    // Strip leading "1 - " or "2 - "
    if let Some((left, right)) = s.split_once(" - ") {
        if left.trim().chars().all(|c| c.is_ascii_digit()) && right.trim().len() >= 4 {
            s = right.trim().to_string();
        }
    }
    // Take part before " - " or ": "
    for sep in [" - ", ": ", " – "] {
        if let Some((left, _)) = s.split_once(sep) {
            if left.trim().len() >= 4 {
                s = left.trim().to_string();
                break;
            }
        }
    }
    // Strip trailing sequel number ` 2`, ` 3`, ` II`, ` III`, ` IV`, ` Part 2`, ` Teil 2`
    let tokens: Vec<&str> = s.split_whitespace().collect();
    if tokens.len() >= 2 {
        let last = tokens.last().unwrap().to_ascii_lowercase();
        let is_seq = matches!(
            last.as_str(),
            "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "ii" | "iii" | "iv" | "v" | "vi"
        );
        if is_seq {
            let mut end = tokens.len() - 1;
            if end >= 2 && matches!(tokens[end - 1].to_ascii_lowercase().as_str(), "teil" | "part" | "episode" | "vol" | "vol.") {
                end -= 1;
            }
            s = tokens[..end].join(" ");
        }
    }
    let trimmed = s.trim();
    if trimmed.len() < 4 {
        return None;
    }
    let key = slug(trimmed);
    if key.len() < 4 || matches!(key.as_str(), "the-movie" | "part" | "teil" | "film") {
        return None;
    }
    Some((key, trimmed.to_string()))
}

fn compare_franchise_order(a: &MediaItemSummary, b: &MediaItemSummary) -> std::cmp::Ordering {
    let a_extra = is_extra_title(&a.title);
    let b_extra = is_extra_title(&b.title);
    a_extra
        .cmp(&b_extra)
        .then_with(|| {
            // If both have explicit part numbers (e.g. `1 - Harry Potter`..`8 - Harry Potter` or `Star Wars Episode I..VI`), sort by part number!
            match (extract_part_number(&a.title), extract_part_number(&b.title)) {
                (Some(pa), Some(pb)) => pa.cmp(&pb),
                _ => std::cmp::Ordering::Equal,
            }
        })
        .then_with(|| {
            let ya = a.release_year.unwrap_or(9999);
            let yb = b.release_year.unwrap_or(9999);
            ya.cmp(&yb)
        })
        .then_with(|| a.sort_title.cmp(&b.sort_title))
}

fn is_extra_title(title: &str) -> bool {
    let low = title.to_ascii_lowercase();
    low.contains("extras ")
        || low.contains("extra ")
        || low.contains("commentary")
        || low.contains("creditless")
        || low.contains("intro amv")
        || low.contains("making of")
        || low.contains("bonus")
}

fn extract_part_number(title: &str) -> Option<i64> {
    let trimmed = title.trim();
    // 1. Leading "1 - Title", "2 - Title"
    if let Some((left, _)) = trimmed.split_once(" - ") {
        if let Ok(n) = left.trim().parse::<i64>() {
            if (1..=30).contains(&n) {
                return Some(n * 10);
            }
        }
    }
    let tokens: Vec<String> = trimmed
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
        .collect();
    // 2. Check for main sequel number + optional sub-part ("Panem 3 - Mockingjay - Teil 1" -> 31, "Teil 2" -> 32; "Panem 2" -> 20)
    let mut main_num: Option<i64> = None;
    let mut sub_part: i64 = 0;
    for i in 0..tokens.len() {
        if tokens[i] == "episode" && i + 1 < tokens.len() {
            if let Some(n) = parse_num_or_roman(&tokens[i + 1]) {
                return Some(n * 10);
            }
        }
        if matches!(tokens[i].as_str(), "teil" | "part") && i + 1 < tokens.len() {
            if let Some(n) = parse_num_or_roman(&tokens[i + 1]) {
                sub_part = n;
            }
        } else if i > 0 && main_num.is_none() {
            if let Ok(n) = tokens[i].parse::<i64>() {
                if (2..=15).contains(&n) {
                    main_num = Some(n);
                }
            }
        }
    }
    if let Some(m) = main_num {
        return Some(m * 10 + sub_part);
    }
    if sub_part > 0 {
        return Some(sub_part * 10);
    }
    None
}

fn parse_num_or_roman(s: &str) -> Option<i64> {
    if let Ok(n) = s.parse::<i64>() {
        return Some(n);
    }
    match s {
        "i" => Some(1),
        "ii" => Some(2),
        "iii" => Some(3),
        "iv" => Some(4),
        "v" => Some(5),
        "vi" => Some(6),
        "vii" => Some(7),
        "viii" => Some(8),
        "ix" => Some(9),
        "x" => Some(10),
        _ => None,
    }
}

fn pick_primary_kind(items: &[MediaItemSummary]) -> String {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for it in items {
        if !is_extra_title(&it.title) {
            *counts.entry(it.kind.as_str()).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .map(|(k, _)| k.to_string())
        .unwrap_or_else(|| items[0].kind.clone())
}

fn normalize_for_match(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '&' { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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
