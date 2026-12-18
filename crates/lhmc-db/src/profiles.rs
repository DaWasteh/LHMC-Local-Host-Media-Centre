use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::models::{
    CreateProfileInput, KidsParentalSettings, KidsParentalStatus, LinkedWatchlistBadge,
    LinkedWatchlistShelf, MediaItemSummary, ParentalPinState, PlaylistDetail, PlaylistSummary,
    ProfilePlaylistsResponse, ProfileRatingEntry, ProfileRecord, ProfileRef, UpdateProfileInput,
    UserRating,
};
use crate::repo::{load_all_profile_ratings_and_progress, load_media_summaries_by_ids};
use crate::{now_unix_secs, Database, DbError, DbResult};

pub const DEFAULT_PROFILE_ID: &str = "basti";
const PIN_HASH_META_KEY: &str = "parental_pin_hash";

impl Database {
    /// Resolves an incoming profile ID (header or query param), falling back cleanly
    /// to `'basti'` or the first existing profile so older clients keep working seamlessly.
    pub fn resolve_profile_id(&self, requested: Option<&str>) -> DbResult<String> {
        self.with_read_conn(|conn| resolve_profile_id_conn(conn, requested))
    }

    pub fn list_profiles(&self) -> DbResult<Vec<ProfileRecord>> {
        self.with_read_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, avatar_key, avatar_color, is_group, is_kids,
                        kids_mode_policy, kids_allowed_kinds_json, kids_blocked_genres_json,
                        kids_daily_limit_minutes, kids_bedtime_start, kids_bedtime_end,
                        created_at, updated_at
                 FROM profiles
                 ORDER BY is_kids ASC, is_group ASC, created_at ASC, name ASC",
            )?;
            let base: Vec<_> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)? != 0,
                        r.get::<_, i64>(5)? != 0,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, String>(8)?,
                        r.get::<_, Option<i64>>(9)?,
                        r.get::<_, Option<String>>(10)?,
                        r.get::<_, Option<String>>(11)?,
                        r.get::<_, i64>(12)?,
                        r.get::<_, i64>(13)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let by_id: HashMap<String, ProfileRef> = base
                .iter()
                .map(|row| {
                    (
                        row.0.clone(),
                        ProfileRef {
                            id: row.0.clone(),
                            name: row.1.clone(),
                            avatar_key: row.2.clone(),
                            avatar_color: row.3.clone(),
                            is_group: row.4,
                            is_kids: row.5,
                        },
                    )
                })
                .collect();

            let mut mstmt =
                conn.prepare("SELECT group_profile_id, member_profile_id FROM profile_members")?;
            let pairs: Vec<(String, String)> = mstmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut members_map: HashMap<String, Vec<ProfileRef>> = HashMap::new();
            let mut groups_map: HashMap<String, Vec<ProfileRef>> = HashMap::new();
            for (gid, mid) in pairs {
                if let Some(mref) = by_id.get(&mid) {
                    members_map.entry(gid.clone()).or_default().push(mref.clone());
                }
                if let Some(gref) = by_id.get(&gid) {
                    groups_map.entry(mid).or_default().push(gref.clone());
                }
            }

            // Load kids allow/block item rules
            let mut rstmt =
                conn.prepare("SELECT profile_id, media_item_id, rule FROM kids_item_rules")?;
            let rule_rows: Vec<(String, String, String)> = rstmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut allowed_map: HashMap<String, Vec<String>> = HashMap::new();
            let mut blocked_map: HashMap<String, Vec<String>> = HashMap::new();
            for (pid, mid, rule) in rule_rows {
                if rule == "allow" {
                    allowed_map.entry(pid).or_default().push(mid);
                } else {
                    blocked_map.entry(pid).or_default().push(mid);
                }
            }

            let out = base
                .into_iter()
                .map(|row| {
                    let (
                        id,
                        name,
                        avatar_key,
                        avatar_color,
                        is_group,
                        is_kids,
                        kids_policy,
                        kids_kinds_json,
                        kids_genres_json,
                        daily_limit,
                        bed_start,
                        bed_end,
                        created_at,
                        updated_at,
                    ) = row;

                    let mut members = members_map.remove(&id).unwrap_or_default();
                    members.sort_by(|a, b| a.name.cmp(&b.name));
                    let mut linked_groups = groups_map.remove(&id).unwrap_or_default();
                    linked_groups.sort_by(|a, b| a.name.cmp(&b.name));

                    let kids_settings = if is_kids {
                        Some(KidsParentalSettings {
                            policy: kids_policy,
                            allowed_kinds: serde_json::from_str(&kids_kinds_json)
                                .unwrap_or_else(|_| default_kids_kinds()),
                            blocked_genres: serde_json::from_str(&kids_genres_json)
                                .unwrap_or_else(|_| default_kids_blocked_genres()),
                            daily_limit_minutes: daily_limit,
                            bedtime_start: bed_start,
                            bedtime_end: bed_end,
                            allowed_item_ids: allowed_map.remove(&id).unwrap_or_default(),
                            blocked_item_ids: blocked_map.remove(&id).unwrap_or_default(),
                        })
                    } else {
                        None
                    };

                    ProfileRecord {
                        id,
                        name,
                        avatar_key,
                        avatar_color,
                        is_group,
                        is_kids,
                        kids_settings,
                        members,
                        linked_groups,
                        created_at,
                        updated_at,
                    }
                })
                .collect();
            Ok(out)
        })
    }

    pub fn get_profile(&self, profile_id: &str) -> DbResult<ProfileRecord> {
        let all = self.list_profiles()?;
        all.into_iter()
            .find(|p| p.id == profile_id)
            .ok_or_else(|| DbError::NotFound(format!("profile {profile_id}")))
    }

    pub fn create_profile(&self, input: &CreateProfileInput) -> DbResult<ProfileRecord> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DbError::Validation("Profilname darf nicht leer sein".into()));
        }
        let is_kids = input.is_kids;
        let is_group = !is_kids && (input.is_group || input.member_ids.len() >= 2);
        if is_group && input.member_ids.len() < 2 {
            return Err(DbError::Validation(
                "Ein gemeinsamer Duo-/Gruppen-Account braucht mindestens 2 Einzelprofile".into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let wl_id = format!("wl_{id}");
        let wl_name = if is_group {
            "Gemeinsame Watchlist"
        } else {
            "Watchlist"
        };
        let avatar_key = if input.avatar_key.trim().is_empty() {
            if is_kids {
                "🧒"
            } else if is_group {
                "💑"
            } else {
                "🎬"
            }
        } else {
            input.avatar_key.trim()
        };
        let avatar_color = sanitize_hex_color(&input.avatar_color).unwrap_or_else(|| {
            if is_kids {
                "#16a34a"
            } else if is_group {
                "#9333ea"
            } else {
                "#e50914"
            }
            .to_string()
        });

        let policy = match input.kids_policy.as_deref() {
            Some("filter") => "filter",
            _ => "allowlist",
        };
        let allowed_kinds_json = serde_json::to_string(
            &input
                .kids_allowed_kinds
                .clone()
                .unwrap_or_else(default_kids_kinds),
        )
        .unwrap_or_else(|_| "[]".into());
        let blocked_genres_json = serde_json::to_string(
            &input
                .kids_blocked_genres
                .clone()
                .unwrap_or_else(default_kids_blocked_genres),
        )
        .unwrap_or_else(|_| "[]".into());
        let daily_limit = input.kids_daily_limit_minutes.filter(|&m| m > 0);
        let bed_start = input
            .kids_bedtime_start
            .as_deref()
            .and_then(sanitize_hhmm);
        let bed_end = input
            .kids_bedtime_end
            .as_deref()
            .and_then(sanitize_hhmm);

        let now = now_unix_secs();

        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO profiles (
                    id, name, avatar_key, avatar_color, is_group, is_kids,
                    kids_mode_policy, kids_allowed_kinds_json, kids_blocked_genres_json,
                    kids_daily_limit_minutes, kids_bedtime_start, kids_bedtime_end,
                    created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
                params![
                    &id,
                    name,
                    avatar_key,
                    avatar_color,
                    if is_group { 1 } else { 0 },
                    if is_kids { 1 } else { 0 },
                    policy,
                    &allowed_kinds_json,
                    &blocked_genres_json,
                    daily_limit,
                    &bed_start,
                    &bed_end,
                    now
                ],
            )?;

            if is_group {
                let mut seen = HashSet::new();
                for mid in &input.member_ids {
                    if mid != &id && seen.insert(mid.clone()) {
                        tx.execute(
                            "INSERT OR IGNORE INTO profile_members (group_profile_id, member_profile_id)
                             VALUES (?1, ?2)",
                            params![&id, mid],
                        )?;
                    }
                }
            }

            // [SEC-C2] Only store an initial parent PIN if NO PIN is configured yet!
            // Existing PINs can NEVER be overwritten via profile creation.
            if is_kids {
                if let Some(ref raw_pin) = input.parental_pin {
                    let clean_pin = raw_pin.trim();
                    if clean_pin.len() >= 4 {
                        let already_set: bool = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM server_meta WHERE key = ?1 AND value != '')",
                            params![PIN_HASH_META_KEY],
                            |r| r.get(0),
                        )?;
                        if !already_set {
                            let hash = hash_parental_pin(clean_pin);
                            tx.execute(
                                "INSERT INTO server_meta (key, value, updated_at) VALUES (?1, ?2, ?3)
                                 ON CONFLICT(key) DO NOTHING",
                                params![PIN_HASH_META_KEY, &hash, now],
                            )?;
                        }
                    }
                }
            }

            tx.execute(
                "INSERT INTO playlists (id, profile_id, name, is_watchlist, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 1, ?4, ?4)",
                params![&wl_id, &id, wl_name, now],
            )?;
            tx.commit()?;
            Ok(())
        })?;

        self.get_profile(&id)
    }

    pub fn update_profile(&self, id: &str, input: &UpdateProfileInput) -> DbResult<ProfileRecord> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let exists: Option<i64> = conn
                .query_row("SELECT is_group FROM profiles WHERE id = ?1", params![id], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(is_group_int) = exists else {
                return Err(DbError::NotFound(format!("profile {id}")));
            };

            let tx = conn.unchecked_transaction()?;
            if let Some(ref name) = input.name {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return Err(DbError::Validation("Profilname darf nicht leer sein".into()));
                }
                tx.execute(
                    "UPDATE profiles SET name = ?1, updated_at = ?2 WHERE id = ?3",
                    params![trimmed, now, id],
                )?;
            }
            if let Some(ref av) = input.avatar_key {
                if !av.trim().is_empty() {
                    tx.execute(
                        "UPDATE profiles SET avatar_key = ?1, updated_at = ?2 WHERE id = ?3",
                        params![av.trim(), now, id],
                    )?;
                }
            }
            if let Some(ref col) = input.avatar_color {
                if let Some(valid_hex) = sanitize_hex_color(col) {
                    tx.execute(
                        "UPDATE profiles SET avatar_color = ?1, updated_at = ?2 WHERE id = ?3",
                        params![valid_hex, now, id],
                    )?;
                } else {
                    return Err(DbError::Validation(
                        "avatar_color muss ein gültiger Hex-Farbcode (#RRGGBB) sein".into(),
                    ));
                }
            }
            if let Some(is_k) = input.is_kids {
                tx.execute(
                    "UPDATE profiles SET is_kids = ?1, updated_at = ?2 WHERE id = ?3",
                    params![if is_k { 1 } else { 0 }, now, id],
                )?;
            }
            if let Some(ref pol) = input.kids_policy {
                let p = if pol == "filter" { "filter" } else { "allowlist" };
                tx.execute(
                    "UPDATE profiles SET kids_mode_policy = ?1, updated_at = ?2 WHERE id = ?3",
                    params![p, now, id],
                )?;
            }
            if let Some(ref kinds) = input.kids_allowed_kinds {
                let json = serde_json::to_string(kinds).unwrap_or_else(|_| "[]".into());
                tx.execute(
                    "UPDATE profiles SET kids_allowed_kinds_json = ?1, updated_at = ?2 WHERE id = ?3",
                    params![&json, now, id],
                )?;
            }
            if let Some(ref genres) = input.kids_blocked_genres {
                let json = serde_json::to_string(genres).unwrap_or_else(|_| "[]".into());
                tx.execute(
                    "UPDATE profiles SET kids_blocked_genres_json = ?1, updated_at = ?2 WHERE id = ?3",
                    params![&json, now, id],
                )?;
            }
            if let Some(limit_opt) = input.kids_daily_limit_minutes {
                let clean = limit_opt.filter(|&m| m > 0);
                tx.execute(
                    "UPDATE profiles SET kids_daily_limit_minutes = ?1, updated_at = ?2 WHERE id = ?3",
                    params![clean, now, id],
                )?;
            }
            if let Some(ref bs_opt) = input.kids_bedtime_start {
                let clean = bs_opt.as_deref().and_then(sanitize_hhmm);
                tx.execute(
                    "UPDATE profiles SET kids_bedtime_start = ?1, updated_at = ?2 WHERE id = ?3",
                    params![clean, now, id],
                )?;
            }
            if let Some(ref be_opt) = input.kids_bedtime_end {
                let clean = be_opt.as_deref().and_then(sanitize_hhmm);
                tx.execute(
                    "UPDATE profiles SET kids_bedtime_end = ?1, updated_at = ?2 WHERE id = ?3",
                    params![clean, now, id],
                )?;
            }
            if let Some(ref mids) = input.member_ids {
                if is_group_int != 0 {
                    if mids.len() < 2 {
                        return Err(DbError::Validation(
                            "Ein Duo-/Gruppen-Account braucht mindestens 2 Mitglieder".into(),
                        ));
                    }
                    tx.execute(
                        "DELETE FROM profile_members WHERE group_profile_id = ?1",
                        params![id],
                    )?;
                    let mut seen = HashSet::new();
                    for mid in mids {
                        if mid != id && seen.insert(mid.clone()) {
                            tx.execute(
                                "INSERT OR IGNORE INTO profile_members (group_profile_id, member_profile_id)
                                 VALUES (?1, ?2)",
                                params![id, mid],
                            )?;
                        }
                    }
                    tx.execute(
                        "UPDATE profiles SET updated_at = ?1 WHERE id = ?2",
                        params![now, id],
                    )?;
                }
            }
            tx.commit()?;
            Ok(())
        })?;
        self.get_profile(id)
    }

    pub fn delete_profile(&self, id: &str) -> DbResult<bool> {
        self.with_conn(|conn| {
            let row: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT is_group, is_kids FROM profiles WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((is_g, is_k)) = row else {
                return Ok(false);
            };
            if is_g == 0 && is_k == 0 {
                let adult_count: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM profiles WHERE is_group = 0 AND is_kids = 0",
                    [],
                    |r| r.get(0),
                )?;
                if adult_count <= 1 {
                    return Err(DbError::Validation(
                        "Das letzte Erwachsenen-Profil kann nicht gelöscht werden".into(),
                    ));
                }
            }
            let affected = conn.execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
            Ok(affected > 0)
        })
    }

    // ========================================================================
    // PARENTAL PIN (AUTOMATICALLY INACTIVE UNTIL A KIDS PROFILE EXISTS!)
    // ========================================================================

    pub fn get_parental_pin_state(&self) -> DbResult<ParentalPinState> {
        self.with_read_conn(|conn| {
            let pin_configured: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM server_meta WHERE key = ?1 AND value != '')",
                    params![PIN_HASH_META_KEY],
                    |r| r.get(0),
                )?;
            let has_kids_profiles: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM profiles WHERE is_kids = 1)",
                [],
                |r| r.get(0),
            )?;
            Ok(ParentalPinState {
                pin_configured,
                has_kids_profiles,
                pin_required_for_adults: has_kids_profiles && pin_configured,
            })
        })
    }

    pub fn set_parental_pin(&self, new_pin: &str) -> DbResult<ParentalPinState> {
        let trimmed = new_pin.trim();
        if trimmed.len() < 4 {
            return Err(DbError::Validation(
                "Eltern-PIN muss mindestens 4 Zeichen/Ziffern haben".into(),
            ));
        }
        let hash = hash_parental_pin(trimmed);
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO server_meta (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![PIN_HASH_META_KEY, &hash, now],
            )?;
            Ok(())
        })?;
        self.get_parental_pin_state()
    }

    pub fn verify_parental_pin(&self, pin: &str) -> DbResult<bool> {
        self.with_read_conn(|conn| {
            let stored: Option<String> = conn
                .query_row(
                    "SELECT value FROM server_meta WHERE key = ?1",
                    params![PIN_HASH_META_KEY],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(ref h) = stored else {
                // No PIN set yet -> allow
                return Ok(true);
            };
            Ok(verify_pin_hash(pin.trim(), h))
        })
    }

    // ========================================================================
    // KIDS CONTENT RULES, WATCHTIMER & BEDTIME ENFORCEMENT
    // ========================================================================

    /// Sets (`"allow"` / `"block"`) or clears (`None`) a parental content rule for a media item on a Kids profile.
    pub fn set_kids_item_rule(
        &self,
        kids_profile_id: &str,
        media_item_id: &str,
        rule: Option<&str>,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            match rule {
                Some("allow") | Some("block") => {
                    let r = rule.unwrap();
                    conn.execute(
                        "INSERT INTO kids_item_rules (profile_id, media_item_id, rule, updated_at)
                         VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
                            rule = excluded.rule, updated_at = excluded.updated_at",
                        params![kids_profile_id, media_item_id, r, now],
                    )?;
                }
                _ => {
                    conn.execute(
                        "DELETE FROM kids_item_rules WHERE profile_id = ?1 AND media_item_id = ?2",
                        params![kids_profile_id, media_item_id],
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Bulk-applies a Kids allow/block rule across multiple items (e.g., an entire Franchise like Asterix or Ice Age!).
    pub fn set_kids_items_rule_bulk(
        &self,
        kids_profile_id: &str,
        media_item_ids: &[String],
        rule: Option<&str>,
    ) -> DbResult<usize> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            let mut count = 0usize;
            for mid in media_item_ids {
                match rule {
                    Some("allow") | Some("block") => {
                        tx.execute(
                            "INSERT INTO kids_item_rules (profile_id, media_item_id, rule, updated_at)
                             VALUES (?1, ?2, ?3, ?4)
                             ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
                                rule = excluded.rule, updated_at = excluded.updated_at",
                            params![kids_profile_id, mid, rule.unwrap(), now],
                        )?;
                    }
                    _ => {
                        tx.execute(
                            "DELETE FROM kids_item_rules WHERE profile_id = ?1 AND media_item_id = ?2",
                            params![kids_profile_id, mid],
                        )?;
                    }
                }
                count += 1;
            }
            tx.commit()?;
            Ok(count)
        })
    }

    pub fn get_kids_parental_status(&self, profile_id: &str) -> DbResult<KidsParentalStatus> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        self.with_read_conn(|conn| get_kids_parental_status_conn(conn, &pid))
    }

    /// Server-side Kids Mode content gate: verifies whether a specific `media_item_id` is allowed
    /// to be viewed/streamed by `profile_id` (enforcing allowlist, allowed kinds, blocked genres,
    /// and per-item rules). Always `true` for non-Kids profiles.
    pub fn is_media_allowed_for_profile(
        &self,
        profile_id: &str,
        media_item_id: &str,
    ) -> DbResult<bool> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        self.with_read_conn(|conn| {
            let kids_row: Option<(i64, String, String, String)> = conn
                .query_row(
                    "SELECT is_kids, kids_mode_policy, kids_allowed_kinds_json, kids_blocked_genres_json
                     FROM profiles WHERE id = ?1",
                    params![&pid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let Some((is_kids, policy, kinds_json, genres_json)) = kids_row else {
                return Ok(true);
            };
            if is_kids == 0 {
                return Ok(true);
            }

            let item_row: Option<(String, String)> = conn
                .query_row(
                    "SELECT kind, genres_json FROM media_items WHERE id = ?1",
                    params![media_item_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((kind, item_genres_json)) = item_row else {
                return Ok(false);
            };

            let allowed_kinds: Vec<String> = serde_json::from_str(&kinds_json).unwrap_or_default();
            if !allowed_kinds.iter().any(|k| k == &kind) {
                return Ok(false);
            }

            let rule: Option<String> = conn
                .query_row(
                    "SELECT rule FROM kids_item_rules WHERE profile_id = ?1 AND media_item_id = ?2",
                    params![&pid, media_item_id],
                    |r| r.get(0),
                )
                .optional()?;

            if policy == "allowlist" {
                return Ok(rule.as_deref() == Some("allow"));
            }
            if rule.as_deref() == Some("block") {
                return Ok(false);
            }
            if rule.as_deref() == Some("allow") {
                return Ok(true);
            }
            let blocked_genres: Vec<String> = serde_json::from_str::<Vec<String>>(&genres_json)
                .unwrap_or_default()
                .into_iter()
                .map(|g| g.to_lowercase())
                .collect();
            let item_genres: Vec<String> =
                serde_json::from_str(&item_genres_json).unwrap_or_default();
            let blocked = item_genres
                .iter()
                .any(|g| blocked_genres.iter().any(|bg| g.to_lowercase().contains(bg)));
            Ok(!blocked)
        })
    }

    pub fn record_kids_watch_seconds(&self, profile_id: &str, delta_secs: i64) -> DbResult<KidsParentalStatus> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let add = delta_secs.clamp(0, 600);
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let is_kids: bool = conn
                .query_row("SELECT is_kids FROM profiles WHERE id = ?1", params![&pid], |r| {
                    Ok(r.get::<_, i64>(0)? != 0)
                })
                .unwrap_or(false);
            if is_kids && add > 0 {
                let today: String = conn.query_row("SELECT date('now','localtime')", [], |r| r.get(0))?;
                conn.execute(
                    "INSERT INTO kids_watch_usage (profile_id, usage_date, watched_seconds, bonus_minutes, updated_at)
                     VALUES (?1, ?2, ?3, 0, ?4)
                     ON CONFLICT(profile_id, usage_date) DO UPDATE SET
                        watched_seconds = kids_watch_usage.watched_seconds + excluded.watched_seconds,
                        updated_at = excluded.updated_at",
                    params![&pid, &today, add, now],
                )?;
            }
            get_kids_parental_status_conn(conn, &pid)
        })
    }

    pub fn grant_kids_bonus_minutes(&self, profile_id: &str, bonus_minutes: i64) -> DbResult<KidsParentalStatus> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let bonus = bonus_minutes.clamp(1, 300);
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let today: String = conn.query_row("SELECT date('now','localtime')", [], |r| r.get(0))?;
            conn.execute(
                "INSERT INTO kids_watch_usage (profile_id, usage_date, watched_seconds, bonus_minutes, updated_at)
                 VALUES (?1, ?2, 0, ?3, ?4)
                 ON CONFLICT(profile_id, usage_date) DO UPDATE SET
                    bonus_minutes = kids_watch_usage.bonus_minutes + excluded.bonus_minutes,
                    updated_at = excluded.updated_at",
                params![&pid, &today, bonus, now],
            )?;
            get_kids_parental_status_conn(conn, &pid)
        })
    }

    // ========================================================================
    // WATCHLISTS & CUSTOM PLAYLISTS (SEPARATE SOLO / DUO WITH CROSS-VISIBILITY)
    // ========================================================================

    pub fn ensure_watchlist_id(&self, profile_id: &str) -> DbResult<String> {
        self.with_conn(|conn| ensure_watchlist_id_conn(conn, profile_id))
    }

    pub fn list_playlists_for_profile(&self, profile_id: &str) -> DbResult<ProfilePlaylistsResponse> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        self.with_read_conn(|conn| {
            let own = load_playlists_for_owner_conn(conn, &pid, &pid)?;

            let mut gstmt = conn.prepare(
                "SELECT group_profile_id FROM profile_members WHERE member_profile_id = ?1",
            )?;
            let group_ids: Vec<String> = gstmt
                .query_map(params![&pid], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?;

            let mut linked_groups = Vec::new();
            for gid in group_ids {
                let mut gpls = load_playlists_for_owner_conn(conn, &gid, &pid)?;
                linked_groups.append(&mut gpls);
            }

            Ok(ProfilePlaylistsResponse { own, linked_groups })
        })
    }

    pub fn create_playlist(&self, profile_id: &str, name: &str) -> DbResult<PlaylistSummary> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(DbError::Validation("Playlist-Name darf nicht leer sein".into()));
        }
        let id = Uuid::new_v4().to_string();
        let now = now_unix_secs();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO playlists (id, profile_id, name, is_watchlist, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 0, ?4, ?4)",
                params![&id, &pid, trimmed, now],
            )?;
            load_playlist_summary_conn(conn, &id)?
                .ok_or_else(|| DbError::NotFound(format!("playlist {id}")))
        })
    }

    pub fn delete_playlist(&self, playlist_id: &str) -> DbResult<bool> {
        self.with_conn(|conn| {
            let is_wl: Option<i64> = conn
                .query_row(
                    "SELECT is_watchlist FROM playlists WHERE id = ?1",
                    params![playlist_id],
                    |r| r.get(0),
                )
                .optional()?;
            match is_wl {
                None => Ok(false),
                Some(1) => Err(DbError::Validation(
                    "Die Standard-Watchlist eines Profils kann nicht gelöscht werden".into(),
                )),
                Some(_) => {
                    let n = conn.execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])?;
                    Ok(n > 0)
                }
            }
        })
    }

    pub fn add_playlist_item(
        &self,
        playlist_id: &str,
        media_item_id: &str,
        note: Option<&str>,
    ) -> DbResult<()> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let pl_exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM playlists WHERE id = ?1)",
                params![playlist_id],
                |r| r.get(0),
            )?;
            if !pl_exists {
                return Err(DbError::NotFound(format!("playlist {playlist_id}")));
            }
            let next_pos: i64 = conn.query_row(
                "SELECT COALESCE(MAX(position), 0) + 1 FROM playlist_items WHERE playlist_id = ?1",
                params![playlist_id],
                |r| r.get(0),
            )?;
            conn.execute(
                "INSERT INTO playlist_items (playlist_id, media_item_id, position, note, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(playlist_id, media_item_id) DO UPDATE SET
                    note = COALESCE(excluded.note, playlist_items.note)",
                params![playlist_id, media_item_id, next_pos, note, now],
            )?;
            conn.execute(
                "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
                params![now, playlist_id],
            )?;
            Ok(())
        })
    }

    pub fn remove_playlist_item(&self, playlist_id: &str, media_item_id: &str) -> DbResult<bool> {
        let now = now_unix_secs();
        self.with_conn(|conn| {
            let n = conn.execute(
                "DELETE FROM playlist_items WHERE playlist_id = ?1 AND media_item_id = ?2",
                params![playlist_id, media_item_id],
            )?;
            if n > 0 {
                let _ = conn.execute(
                    "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
                    params![now, playlist_id],
                );
            }
            Ok(n > 0)
        })
    }

    pub fn toggle_watchlist_item(&self, profile_id: &str, media_item_id: &str) -> DbResult<bool> {
        let pid = self.resolve_profile_id(Some(profile_id))?;
        let wl_id = self.ensure_watchlist_id(&pid)?;
        let already: bool = self.with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM playlist_items WHERE playlist_id = ?1 AND media_item_id = ?2)",
                params![&wl_id, media_item_id],
                |r| r.get(0),
            )?)
        })?;
        if already {
            self.remove_playlist_item(&wl_id, media_item_id)?;
            Ok(false)
        } else {
            self.add_playlist_item(&wl_id, media_item_id, None)?;
            Ok(true)
        }
    }
}

// ============================================================================
// INTERNAL HELPERS (KIDS FILTER, WATCHTIMER, WATCHLIST BADGES & CO-WATCH SCORES)
// ============================================================================

fn default_kids_kinds() -> Vec<String> {
    vec![
        "movie".into(),
        "series".into(),
        "anime".into(),
        "book".into(),
        "audiobook".into(),
        "music".into(),
    ]
}

fn default_kids_blocked_genres() -> Vec<String> {
    vec![
        "Horror".into(),
        "Thriller".into(),
        "Krimi".into(),
        "Crime".into(),
        "Krieg".into(),
        "War".into(),
    ]
}

fn sanitize_hex_color(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.len() == 7 && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(t.to_ascii_lowercase())
    } else {
        None
    }
}

fn sanitize_hhmm(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.len() != 5 {
        return None;
    }
    let (hh, mm) = t.split_once(':')?;
    let h: u8 = hh.parse().ok()?;
    let m: u8 = mm.parse().ok()?;
    if h <= 23 && m <= 59 {
        Some(format!("{h:02}:{m:02}"))
    } else {
        None
    }
}

const PIN_KDF_ROUNDS: u32 = 200_000;

fn stretch_pin_hash(salt: &str, pin: &str, rounds: u32) -> [u8; 32] {
    let mut state = *blake3::hash(format!("lhmc-pin-v2:{salt}:{pin}").as_bytes()).as_bytes();
    let salt_bytes = salt.as_bytes();
    for i in 0..rounds {
        let mut hasher = blake3::Hasher::new_keyed(&state);
        hasher.update(salt_bytes);
        hasher.update(&i.to_le_bytes());
        state = *hasher.finalize().as_bytes();
    }
    state
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn hash_parental_pin(pin: &str) -> String {
    let salt = Uuid::new_v4().to_string();
    let derived = stretch_pin_hash(&salt, pin, PIN_KDF_ROUNDS);
    let hex: String = derived.iter().map(|b| format!("{b:02x}")).collect();
    format!("v2:{PIN_KDF_ROUNDS}:{salt}:{hex}")
}

fn verify_pin_hash(pin: &str, stored: &str) -> bool {
    if let Some(rest) = stored.strip_prefix("v2:") {
        let mut parts = rest.splitn(3, ':');
        let Some(rounds_s) = parts.next() else {
            return false;
        };
        let Ok(rounds) = rounds_s.parse::<u32>() else {
            return false;
        };
        let Some(salt) = parts.next() else {
            return false;
        };
        let Some(expected_hex) = parts.next() else {
            return false;
        };
        let derived = stretch_pin_hash(salt, pin, rounds.clamp(10_000, 1_000_000));
        let actual_hex: String = derived.iter().map(|b| format!("{b:02x}")).collect();
        return ct_eq(actual_hex.as_bytes(), expected_hex.as_bytes());
    }
    // Backwards compatibility for v1 hashes
    let mut parts = stored.splitn(3, ':');
    if parts.next() != Some("v1") {
        return false;
    }
    let Some(salt) = parts.next() else {
        return false;
    };
    let Some(expected) = parts.next() else {
        return false;
    };
    let actual = blake3::hash(format!("lhmc-pin-v1:{salt}:{pin}").as_bytes())
        .to_hex()
        .to_string();
    ct_eq(actual.as_bytes(), expected.as_bytes())
}

pub(crate) fn get_kids_parental_status_conn(
    conn: &Connection,
    profile_id: &str,
) -> DbResult<KidsParentalStatus> {
    type KidsProfileRow = (bool, Option<i64>, Option<String>, Option<String>);
    let row: Option<KidsProfileRow> = conn
        .query_row(
            "SELECT is_kids, kids_daily_limit_minutes, kids_bedtime_start, kids_bedtime_end
             FROM profiles WHERE id = ?1",
            params![profile_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)? != 0,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                ))
            },
        )
        .optional()?;

    let (is_kids, daily_limit, bedtime_start, bedtime_end) =
        row.unwrap_or((false, None, None, None));
    if !is_kids {
        return Ok(KidsParentalStatus {
            profile_id: profile_id.to_string(),
            is_kids: false,
            daily_limit_minutes: None,
            watched_seconds_today: 0,
            bonus_minutes_today: 0,
            remaining_seconds: None,
            bedtime_start: None,
            bedtime_end: None,
            is_bedtime_blocked: false,
            playback_allowed: true,
            block_reason: None,
        });
    }

    let (today, now_hhmm): (String, String) = conn.query_row(
        "SELECT date('now','localtime'), strftime('%H:%M','now','localtime')",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let (watched_secs, bonus_mins): (i64, i64) = conn
        .query_row(
            "SELECT watched_seconds, bonus_minutes FROM kids_watch_usage
             WHERE profile_id = ?1 AND usage_date = ?2",
            params![profile_id, &today],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((0, 0));

    let remaining_seconds = daily_limit.map(|lim| {
        let allowed_total = (lim + bonus_mins) * 60;
        (allowed_total - watched_secs).max(0)
    });

    let is_bedtime_blocked = match (bedtime_start.as_deref(), bedtime_end.as_deref()) {
        (Some(start), Some(end)) => is_within_bedtime(&now_hhmm, start, end),
        _ => false,
    };

    let mut playback_allowed = true;
    let mut block_reason = None;
    if is_bedtime_blocked {
        playback_allowed = false;
        block_reason = Some(format!(
            "Schlafenszeit aktiv ({}–{} Uhr). Eltern können per PIN freischalten.",
            bedtime_start.as_deref().unwrap_or(""),
            bedtime_end.as_deref().unwrap_or("")
        ));
    } else if let Some(rem) = remaining_seconds {
        if rem <= 0 {
            playback_allowed = false;
            block_reason = Some(
                "Tägliche Bildschirmzeit aufgebraucht! Eltern können per PIN Bonuszeit geben."
                    .into(),
            );
        }
    }

    Ok(KidsParentalStatus {
        profile_id: profile_id.to_string(),
        is_kids: true,
        daily_limit_minutes: daily_limit,
        watched_seconds_today: watched_secs,
        bonus_minutes_today: bonus_mins,
        remaining_seconds,
        bedtime_start,
        bedtime_end,
        is_bedtime_blocked,
        playback_allowed,
        block_reason,
    })
}

fn is_within_bedtime(now_hhmm: &str, start: &str, end: &str) -> bool {
    if start == end {
        return false;
    }
    if start < end {
        now_hhmm >= start && now_hhmm < end
    } else {
        // Overnight window e.g. 20:00 -> 07:00
        now_hhmm >= start || now_hhmm < end
    }
}

/// Filters any list of `MediaItemSummary` strictly according to a Kids profile's parental rules!
/// For adult / Duo profiles, this is a zero-cost no-op.
pub(crate) fn filter_summaries_for_kids_conn(
    conn: &Connection,
    profile_id: &str,
    items: Vec<MediaItemSummary>,
) -> DbResult<Vec<MediaItemSummary>> {
    let row: Option<(bool, String, String, String)> = conn
        .query_row(
            "SELECT is_kids, kids_mode_policy, kids_allowed_kinds_json, kids_blocked_genres_json
             FROM profiles WHERE id = ?1",
            params![profile_id],
            |r| Ok((r.get::<_, i64>(0)? != 0, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((true, policy, kinds_json, genres_json)) = row else {
        return Ok(items);
    };

    let allowed_kinds: HashSet<String> = serde_json::from_str::<Vec<String>>(&kinds_json)
        .unwrap_or_else(|_| default_kids_kinds())
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let blocked_genres: HashSet<String> = serde_json::from_str::<Vec<String>>(&genres_json)
        .unwrap_or_else(|_| default_kids_blocked_genres())
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let mut allowed_ids = HashSet::new();
    let mut blocked_ids = HashSet::new();
    {
        let mut st = conn.prepare(
            "SELECT media_item_id, rule FROM kids_item_rules WHERE profile_id = ?1",
        )?;
        for r in st.query_map(params![profile_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (mid, rule) = r?;
            if rule == "allow" {
                allowed_ids.insert(mid);
            } else {
                blocked_ids.insert(mid);
            }
        }
    }

    let filtered = items
        .into_iter()
        .filter(|it| {
            if blocked_ids.contains(&it.id) {
                return false;
            }
            if allowed_ids.contains(&it.id) {
                return true;
            }
            if !allowed_kinds.contains(&it.kind.to_ascii_lowercase()) {
                return false;
            }
            if policy == "allowlist" {
                // Strict parent-approved allowlist mode: ONLY explicitly allowed items are shown!
                return false;
            }
            // Filter mode: allow items in allowed kinds unless they carry a blocked genre
            let has_blocked_genre = it
                .genres
                .iter()
                .any(|g| blocked_genres.contains(&g.to_ascii_lowercase()));
            !has_blocked_genre
        })
        .collect();

    Ok(filtered)
}

pub(crate) fn resolve_profile_id_conn(conn: &Connection, requested: Option<&str>) -> DbResult<String> {
    if let Some(raw) = requested {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM profiles WHERE id = ?1)",
                params![trimmed],
                |r| r.get(0),
            )?;
            if exists {
                return Ok(trimmed.to_string());
            }
        }
    }
    let has_default: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM profiles WHERE id = ?1)",
        params![DEFAULT_PROFILE_ID],
        |r| r.get(0),
    )?;
    if has_default {
        return Ok(DEFAULT_PROFILE_ID.to_string());
    }
    let first: Option<String> = conn
        .query_row(
            "SELECT id FROM profiles ORDER BY is_kids ASC, is_group ASC, created_at ASC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(first.unwrap_or_else(|| DEFAULT_PROFILE_ID.to_string()))
}

pub(crate) fn ensure_watchlist_id_conn(conn: &Connection, profile_id: &str) -> DbResult<String> {
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM playlists WHERE profile_id = ?1 AND is_watchlist = 1 LIMIT 1",
            params![profile_id],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(existing);
    }
    let is_group: i64 = conn
        .query_row("SELECT is_group FROM profiles WHERE id = ?1", params![profile_id], |r| {
            r.get(0)
        })
        .unwrap_or(0);
    let wl_id = format!("wl_{profile_id}");
    let wl_name = if is_group != 0 {
        "Gemeinsame Watchlist"
    } else {
        "Watchlist"
    };
    let now = now_unix_secs();
    conn.execute(
        "INSERT OR IGNORE INTO playlists (id, profile_id, name, is_watchlist, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1, ?4, ?4)",
        params![&wl_id, profile_id, wl_name, now],
    )?;
    Ok(wl_id)
}

fn load_playlist_summary_conn(conn: &Connection, playlist_id: &str) -> DbResult<Option<PlaylistSummary>> {
    conn.query_row(
        "SELECT pl.id, pl.profile_id, p.name, p.avatar_key, p.avatar_color, p.is_group,
                pl.name, pl.is_watchlist,
                (SELECT COUNT(*) FROM playlist_items pi WHERE pi.playlist_id = pl.id)
         FROM playlists pl
         JOIN profiles p ON p.id = pl.profile_id
         WHERE pl.id = ?1",
        params![playlist_id],
        |r| {
            Ok(PlaylistSummary {
                id: r.get(0)?,
                profile_id: r.get(1)?,
                profile_name: r.get(2)?,
                avatar_key: r.get(3)?,
                avatar_color: r.get(4)?,
                is_group_profile: r.get::<_, i64>(5)? != 0,
                name: r.get(6)?,
                is_watchlist: r.get::<_, i64>(7)? != 0,
                item_count: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(DbError::from)
}

fn load_playlists_for_owner_conn(
    conn: &Connection,
    owner_profile_id: &str,
    viewer_profile_id: &str,
) -> DbResult<Vec<PlaylistDetail>> {
    let _ = ensure_watchlist_id_conn(conn, owner_profile_id)?;
    let mut stmt = conn.prepare(
        "SELECT pl.id, pl.profile_id, p.name, p.avatar_key, p.avatar_color, p.is_group,
                pl.name, pl.is_watchlist,
                (SELECT COUNT(*) FROM playlist_items pi WHERE pi.playlist_id = pl.id)
         FROM playlists pl
         JOIN profiles p ON p.id = pl.profile_id
         WHERE pl.profile_id = ?1
         ORDER BY pl.is_watchlist DESC, pl.created_at ASC, pl.name ASC",
    )?;
    let summaries: Vec<PlaylistSummary> = stmt
        .query_map(params![owner_profile_id], |r| {
            Ok(PlaylistSummary {
                id: r.get(0)?,
                profile_id: r.get(1)?,
                profile_name: r.get(2)?,
                avatar_key: r.get(3)?,
                avatar_color: r.get(4)?,
                is_group_profile: r.get::<_, i64>(5)? != 0,
                name: r.get(6)?,
                is_watchlist: r.get::<_, i64>(7)? != 0,
                item_count: r.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut out = Vec::with_capacity(summaries.len());
    for pl in summaries {
        let mut istmt = conn.prepare(
            "SELECT media_item_id FROM playlist_items
             WHERE playlist_id = ?1
             ORDER BY added_at DESC, position ASC",
        )?;
        let ids: Vec<String> = istmt
            .query_map(params![&pl.id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let items = load_media_summaries_by_ids(conn, viewer_profile_id, &ids)?;
        out.push(PlaylistDetail { playlist: pl, items });
    }
    Ok(out)
}

pub(crate) fn load_home_watchlists_conn(
    conn: &Connection,
    profile_id: &str,
) -> DbResult<(Vec<MediaItemSummary>, Vec<LinkedWatchlistShelf>)> {
    let my_wl_id = ensure_watchlist_id_conn(conn, profile_id)?;
    let mut stmt = conn.prepare(
        "SELECT media_item_id FROM playlist_items WHERE playlist_id = ?1 ORDER BY added_at DESC LIMIT 36",
    )?;
    let my_ids: Vec<String> = stmt
        .query_map(params![&my_wl_id], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let my_watchlist = load_media_summaries_by_ids(conn, profile_id, &my_ids)?;

    let mut gstmt = conn.prepare(
        "SELECT p.id, p.name, p.avatar_key, p.avatar_color, pl.id, pl.name
         FROM profile_members pm
         JOIN profiles p ON p.id = pm.group_profile_id
         JOIN playlists pl ON pl.profile_id = p.id AND pl.is_watchlist = 1
         WHERE pm.member_profile_id = ?1
         ORDER BY p.name ASC",
    )?;
    let groups: Vec<(String, String, String, String, String, String)> = gstmt
        .query_map(params![profile_id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut linked_shelves = Vec::new();
    for (gid, gname, gav, gcol, pl_id, pl_name) in groups {
        let mut istmt = conn.prepare(
            "SELECT media_item_id FROM playlist_items WHERE playlist_id = ?1 ORDER BY added_at DESC LIMIT 36",
        )?;
        let ids: Vec<String> = istmt
            .query_map(params![&pl_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        if ids.is_empty() {
            continue;
        }
        let items = load_media_summaries_by_ids(conn, profile_id, &ids)?;
        linked_shelves.push(LinkedWatchlistShelf {
            profile_id: gid,
            profile_name: gname,
            avatar_key: gav,
            avatar_color: gcol,
            playlist_id: pl_id,
            playlist_name: pl_name,
            items,
        });
    }

    Ok((my_watchlist, linked_shelves))
}

pub(crate) fn enrich_profile_context_batch(
    conn: &Connection,
    profile_id: &str,
    items: &mut [MediaItemSummary],
) -> DbResult<()> {
    if items.is_empty() {
        return Ok(());
    }

    let my_wl_id = ensure_watchlist_id_conn(conn, profile_id)?;
    let mut own_wl_set: HashSet<String> = HashSet::new();
    {
        let mut st = conn.prepare("SELECT media_item_id FROM playlist_items WHERE playlist_id = ?1")?;
        for r in st.query_map(params![&my_wl_id], |r| r.get::<_, String>(0))? {
            own_wl_set.insert(r?);
        }
    }

    let mut linked_badges_by_media: HashMap<String, Vec<LinkedWatchlistBadge>> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT pi.media_item_id, p.id, p.name, p.avatar_key, p.avatar_color, pl.id, pl.name
             FROM profile_members pm
             JOIN profiles p ON p.id = pm.group_profile_id
             JOIN playlists pl ON pl.profile_id = p.id
             JOIN playlist_items pi ON pi.playlist_id = pl.id
             WHERE pm.member_profile_id = ?1
             ORDER BY pl.is_watchlist DESC, p.name ASC",
        )?;
        let rows = st.query_map(params![profile_id], |r| {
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
        })?;
        for r in rows {
            let (mid, badge) = r?;
            let entry = linked_badges_by_media.entry(mid).or_default();
            if !entry.iter().any(|b| b.playlist_id == badge.playlist_id) {
                entry.push(badge);
            }
        }
    }

    let member_ids: Vec<String> = {
        let mut st = conn.prepare(
            "SELECT member_profile_id FROM profile_members WHERE group_profile_id = ?1",
        )?;
        let rows: Vec<String> = st
            .query_map(params![profile_id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };

    let item_id_set: HashSet<&str> = items.iter().map(|i| i.id.as_str()).collect();
    let mut ratings_by_media: HashMap<String, Vec<ProfileRatingEntry>> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT ur.media_item_id, ur.profile_id, p.name, p.avatar_key, p.avatar_color,
                    ur.score_10, ur.is_favorite, ur.is_masterpiece, ur.notes
             FROM user_ratings ur
             JOIN profiles p ON p.id = ur.profile_id
             WHERE p.is_group = 0
             ORDER BY p.name ASC",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ProfileRatingEntry {
                    profile_id: r.get(1)?,
                    profile_name: r.get(2)?,
                    avatar_key: r.get(3)?,
                    avatar_color: r.get(4)?,
                    score_10: r.get(5)?,
                    is_favorite: r.get::<_, i64>(6)? != 0,
                    is_masterpiece: r.get::<_, i64>(7)? != 0,
                    notes: r.get(8)?,
                },
            ))
        })?;
        for r in rows {
            let (mid, entry) = r?;
            if item_id_set.contains(mid.as_str()) {
                ratings_by_media.entry(mid).or_default().push(entry);
            }
        }
    }

    let (mut own_ratings_map, mut own_progress_map) =
        load_all_profile_ratings_and_progress(conn, profile_id)?;

    for item in items.iter_mut() {
        item.rating = own_ratings_map.remove(&item.id);
        item.latest_progress = own_progress_map.remove(&item.id);
        item.in_my_watchlist = own_wl_set.contains(&item.id);
        item.linked_group_watchlists = linked_badges_by_media
            .get(&item.id)
            .cloned()
            .unwrap_or_default();

        let all_solo_ratings = ratings_by_media.remove(&item.id).unwrap_or_default();
        if !member_ids.is_empty() {
            let group_member_ratings: Vec<ProfileRatingEntry> = all_solo_ratings
                .into_iter()
                .filter(|r| member_ids.contains(&r.profile_id))
                .collect();
            let scores: Vec<f64> = group_member_ratings.iter().filter_map(|r| r.score_10).collect();
            let avg = if !scores.is_empty() {
                let raw = scores.iter().sum::<f64>() / (scores.len() as f64);
                Some((raw * 10.0).round() / 10.0)
            } else {
                None
            };
            let any_fav = group_member_ratings.iter().any(|r| r.is_favorite);
            let any_master = group_member_ratings.iter().any(|r| r.is_masterpiece);
            if avg.is_some() || any_fav || any_master {
                let base_notes = item.rating.as_ref().and_then(|r| r.notes.clone());
                item.rating = Some(UserRating {
                    media_item_id: item.id.clone(),
                    score_10: avg.or_else(|| item.rating.as_ref().and_then(|r| r.score_10)),
                    is_favorite: any_fav || item.rating.as_ref().map(|r| r.is_favorite).unwrap_or(false),
                    is_masterpiece: any_master
                        || item.rating.as_ref().map(|r| r.is_masterpiece).unwrap_or(false),
                    notes: base_notes,
                    rated_at_ms: 0,
                    updated_at_ms: 0,
                });
            }
            item.member_ratings = group_member_ratings;
        } else {
            item.member_ratings = all_solo_ratings;
        }
    }

    Ok(())
}
