-- LHMC Schema Migration 0005: Household Profiles, Linked Duo/Group Accounts,
-- Strictly Isolated Per-Profile Watch Progress, Multi-Person Co-Watch Ratings,
-- and Separate Solo/Duo Watchlists & Custom Playlists.

PRAGMA foreign_keys = OFF;

-- 1. Household Profiles (Solo accounts, Linked Duo/Group accounts & Kids accounts with Parental Controls)
CREATE TABLE IF NOT EXISTS profiles (
    id                       TEXT PRIMARY KEY NOT NULL,
    name                     TEXT NOT NULL,
    avatar_key               TEXT NOT NULL DEFAULT '🎬',
    avatar_color             TEXT NOT NULL DEFAULT '#e50914',
    is_group                 INTEGER NOT NULL DEFAULT 0 CHECK (is_group IN (0, 1)),
    is_kids                  INTEGER NOT NULL DEFAULT 0 CHECK (is_kids IN (0, 1)),
    kids_mode_policy         TEXT NOT NULL DEFAULT 'allowlist' CHECK (kids_mode_policy IN ('allowlist', 'filter')),
    kids_allowed_kinds_json  TEXT NOT NULL DEFAULT '["movie","series","anime","book","audiobook","music"]',
    kids_blocked_genres_json TEXT NOT NULL DEFAULT '["Horror","Thriller","Krimi","Krieg"]',
    kids_daily_limit_minutes INTEGER,
    kids_bedtime_start       TEXT,
    kids_bedtime_end         TEXT,
    created_at               INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at               INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE IF NOT EXISTS kids_item_rules (
    profile_id    TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    rule          TEXT NOT NULL CHECK (rule IN ('allow', 'block')),
    updated_at    INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (profile_id, media_item_id)
);

CREATE INDEX IF NOT EXISTS idx_kids_item_rules_profile
    ON kids_item_rules (profile_id, rule);

CREATE TABLE IF NOT EXISTS kids_watch_usage (
    profile_id      TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    usage_date      TEXT NOT NULL, -- YYYY-MM-DD local date
    watched_seconds INTEGER NOT NULL DEFAULT 0 CHECK (watched_seconds >= 0),
    bonus_minutes   INTEGER NOT NULL DEFAULT 0 CHECK (bonus_minutes >= 0),
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (profile_id, usage_date)
);

CREATE TABLE IF NOT EXISTS profile_members (
    group_profile_id  TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    member_profile_id TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    PRIMARY KEY (group_profile_id, member_profile_id)
);

-- Seed default household profiles: Basti, Rolo, Bärbel + linked Duo "Rolo & Bärbel"
INSERT OR IGNORE INTO profiles (id, name, avatar_key, avatar_color, is_group) VALUES
    ('basti',        'Basti',         '🎬', '#e50914', 0),
    ('rolo',         'Rolo',          '🎧', '#2563eb', 0),
    ('baerbel',      'Bärbel',        '🌸', '#db2777', 0),
    ('rolo_baerbel', 'Rolo & Bärbel', '💑', '#9333ea', 1);

INSERT OR IGNORE INTO profile_members (group_profile_id, member_profile_id) VALUES
    ('rolo_baerbel', 'rolo'),
    ('rolo_baerbel', 'baerbel');

-- 2. Rebuild watch_progress scoped per (profile_id, content_hash) so Solo & Duo progress NEVER overwrite each other!
CREATE TABLE watch_progress_new (
    profile_id            TEXT NOT NULL DEFAULT 'basti' REFERENCES profiles(id) ON DELETE CASCADE,
    content_hash          TEXT NOT NULL,
    media_item_id         TEXT REFERENCES media_items(id) ON DELETE SET NULL,
    episode_id            TEXT REFERENCES episodes(id) ON DELETE SET NULL,
    position_ms           INTEGER NOT NULL DEFAULT 0 CHECK (position_ms >= 0),
    duration_ms           INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
    locator               TEXT,
    progress_percent      REAL,
    completed             INTEGER NOT NULL DEFAULT 0 CHECK (completed IN (0, 1)),
    play_count            INTEGER NOT NULL DEFAULT 0 CHECK (play_count >= 0),
    manual_override       INTEGER NOT NULL DEFAULT 0 CHECK (manual_override IN (0, 1)),
    last_audio_stream_idx INTEGER,
    last_sub_stream_idx   INTEGER,
    last_external_sub_id  TEXT,
    last_device_id        TEXT,
    client_updated_at_ms  INTEGER NOT NULL,
    server_received_at_ms INTEGER NOT NULL,
    sync_version          INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (profile_id, content_hash)
);

INSERT INTO watch_progress_new (
    profile_id, content_hash, media_item_id, episode_id, position_ms, duration_ms,
    locator, progress_percent, completed, play_count, manual_override,
    last_audio_stream_idx, last_sub_stream_idx, last_external_sub_id,
    last_device_id, client_updated_at_ms, server_received_at_ms, sync_version
)
SELECT
    'basti', content_hash, media_item_id, episode_id, position_ms, duration_ms,
    locator, progress_percent, completed, play_count, manual_override,
    last_audio_stream_idx, last_sub_stream_idx, last_external_sub_id,
    last_device_id, client_updated_at_ms, server_received_at_ms, sync_version
FROM watch_progress;

DROP TABLE watch_progress;
ALTER TABLE watch_progress_new RENAME TO watch_progress;

CREATE INDEX IF NOT EXISTS idx_watch_progress_profile_sync
    ON watch_progress (profile_id, sync_version);
CREATE INDEX IF NOT EXISTS idx_watch_progress_profile_resume
    ON watch_progress (profile_id, completed, client_updated_at_ms DESC);
CREATE INDEX IF NOT EXISTS idx_watch_progress_profile_media
    ON watch_progress (profile_id, media_item_id);

-- 3. Rebuild user_ratings scoped per (profile_id, media_item_id) so every person's score is counted individually!
CREATE TABLE user_ratings_new (
    profile_id      TEXT NOT NULL DEFAULT 'basti' REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id   TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    score_10        REAL CHECK (score_10 IS NULL OR (score_10 >= 1.0 AND score_10 <= 10.0)),
    is_favorite     INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1)),
    is_masterpiece  INTEGER NOT NULL DEFAULT 0 CHECK (is_masterpiece IN (0, 1)),
    notes           TEXT,
    rated_at_ms     INTEGER NOT NULL,
    updated_at_ms   INTEGER NOT NULL,
    PRIMARY KEY (profile_id, media_item_id)
);

INSERT INTO user_ratings_new (
    profile_id, media_item_id, score_10, is_favorite, is_masterpiece, notes, rated_at_ms, updated_at_ms
)
SELECT 'basti', media_item_id, score_10, is_favorite, is_masterpiece, notes, rated_at_ms, updated_at_ms
FROM user_ratings;

DROP TABLE user_ratings;
ALTER TABLE user_ratings_new RENAME TO user_ratings;

CREATE INDEX IF NOT EXISTS idx_user_ratings_profile_score
    ON user_ratings (profile_id, score_10 DESC);

-- 4. Rebuild media_item_tags scoped per (profile_id, media_item_id, tag_id)
CREATE TABLE media_item_tags_new (
    profile_id    TEXT NOT NULL DEFAULT 'basti' REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    tag_id        TEXT NOT NULL REFERENCES user_tags(id) ON DELETE CASCADE,
    PRIMARY KEY (profile_id, media_item_id, tag_id)
);

INSERT OR IGNORE INTO media_item_tags_new (profile_id, media_item_id, tag_id)
SELECT 'basti', media_item_id, tag_id FROM media_item_tags;

DROP TABLE media_item_tags;
ALTER TABLE media_item_tags_new RENAME TO media_item_tags;

-- 5. Rebuild track_preferences scoped per (profile_id, media_item_id)
CREATE TABLE track_preferences_new (
    profile_id            TEXT NOT NULL DEFAULT 'basti' REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id         TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    preferred_audio_lang  TEXT,
    preferred_audio_title TEXT,
    preferred_sub_lang    TEXT,
    preferred_sub_format  TEXT,
    subtitles_enabled     INTEGER NOT NULL DEFAULT 1 CHECK (subtitles_enabled IN (0, 1)),
    updated_at_ms         INTEGER NOT NULL,
    PRIMARY KEY (profile_id, media_item_id)
);

INSERT INTO track_preferences_new (
    profile_id, media_item_id, preferred_audio_lang, preferred_audio_title,
    preferred_sub_lang, preferred_sub_format, subtitles_enabled, updated_at_ms
)
SELECT 'basti', media_item_id, preferred_audio_lang, preferred_audio_title,
       preferred_sub_lang, preferred_sub_format, subtitles_enabled, updated_at_ms
FROM track_preferences;

DROP TABLE track_preferences;
ALTER TABLE track_preferences_new RENAME TO track_preferences;

-- 6. Separate Watchlists & Custom Playlists per Profile (with cross-visibility from linked Duo profiles!)
CREATE TABLE IF NOT EXISTS playlists (
    id           TEXT PRIMARY KEY NOT NULL,
    profile_id   TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    is_watchlist INTEGER NOT NULL DEFAULT 0 CHECK (is_watchlist IN (0, 1)),
    created_at   INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at   INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE IF NOT EXISTS playlist_items (
    playlist_id   TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    media_item_id TEXT NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL DEFAULT 0,
    note          TEXT,
    added_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (playlist_id, media_item_id)
);

CREATE INDEX IF NOT EXISTS idx_playlists_profile
    ON playlists (profile_id, is_watchlist DESC, name ASC);
CREATE INDEX IF NOT EXISTS idx_playlist_items_media
    ON playlist_items (media_item_id);

-- Seed default Watchlist for every household profile
INSERT OR IGNORE INTO playlists (id, profile_id, name, is_watchlist) VALUES
    ('wl_basti',        'basti',        'Watchlist',             1),
    ('wl_rolo',         'rolo',         'Watchlist',             1),
    ('wl_baerbel',      'baerbel',      'Watchlist',             1),
    ('wl_rolo_baerbel', 'rolo_baerbel', 'Gemeinsame Watchlist',  1);

PRAGMA foreign_keys = ON;
