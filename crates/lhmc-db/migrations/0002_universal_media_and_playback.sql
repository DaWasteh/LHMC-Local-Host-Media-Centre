-- LHMC Schema Migration 0002: Universal Media Universe + RAW/JPEG Companion Pairing + HDD Mode
-- Expands media types to: movie, series, anime, music, music_video, book, audiobook, photo
-- Adds HDD sequential-IO flag, companion RAW preview tracking, track/disc ordering,
-- EPUB/book locator progress, and enriched FTS5 search.

PRAGMA foreign_keys = OFF;

-- ============================================================================
-- 1. Rebuild storage_sources with expanded library_type + is_hdd flag
-- ============================================================================
CREATE TABLE storage_sources_new (
    id                  TEXT PRIMARY KEY NOT NULL,
    name                TEXT NOT NULL,
    root_path           TEXT NOT NULL UNIQUE,
    source_kind         TEXT NOT NULL CHECK (source_kind IN (
                            'local_disk', 'removable_usb', 'smb_unc', 'nfs', 'device_local'
                        )) DEFAULT 'local_disk',
    library_type        TEXT NOT NULL CHECK (library_type IN (
                            'mixed', 'movie', 'series', 'anime',
                            'music', 'music_video', 'book', 'audiobook', 'photo'
                        )) DEFAULT 'mixed',
    is_hdd              INTEGER NOT NULL DEFAULT 1 CHECK (is_hdd IN (0, 1)),
    volume_fingerprint  TEXT,
    watch_enabled       INTEGER NOT NULL DEFAULT 1 CHECK (watch_enabled IN (0, 1)),
    is_online           INTEGER NOT NULL DEFAULT 1 CHECK (is_online IN (0, 1)),
    last_seen_online_at INTEGER,
    last_scan_started_at INTEGER,
    last_scan_finished_at INTEGER,
    last_scan_error     TEXT,
    created_at          INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at          INTEGER NOT NULL DEFAULT (unixepoch())
);

INSERT INTO storage_sources_new (
    id, name, root_path, source_kind, library_type, is_hdd, volume_fingerprint,
    watch_enabled, is_online, last_seen_online_at, last_scan_started_at,
    last_scan_finished_at, last_scan_error, created_at, updated_at
)
SELECT
    id, name, root_path, source_kind, library_type, 1, volume_fingerprint,
    watch_enabled, is_online, last_seen_online_at, last_scan_started_at,
    last_scan_finished_at, last_scan_error, created_at, updated_at
FROM storage_sources;

DROP TABLE storage_sources;
ALTER TABLE storage_sources_new RENAME TO storage_sources;

-- ============================================================================
-- 2. Rebuild media_items with all 8 media kinds + artist/author + collection + watched hint
-- ============================================================================
DROP TRIGGER IF EXISTS trg_media_items_fts_insert;
DROP TRIGGER IF EXISTS trg_media_items_fts_update;
DROP TRIGGER IF EXISTS trg_media_items_fts_delete;
DROP TABLE IF EXISTS media_items_fts;

CREATE TABLE media_items_new (
    id                  TEXT PRIMARY KEY NOT NULL,
    kind                TEXT NOT NULL CHECK (kind IN (
                            'movie', 'series', 'anime', 'music',
                            'music_video', 'book', 'audiobook', 'photo'
                        )),
    canonical_key       TEXT NOT NULL UNIQUE,
    title               TEXT NOT NULL,
    original_title      TEXT,
    sort_title          TEXT NOT NULL,
    artist_or_author    TEXT,
    collection_name     TEXT,
    release_year        INTEGER,
    overview            TEXT,
    genres_json         TEXT NOT NULL DEFAULT '[]',
    studios_json        TEXT NOT NULL DEFAULT '[]',
    external_ids_json   TEXT NOT NULL DEFAULT '{}',
    poster_path         TEXT,
    backdrop_path       TEXT,
    logo_path           TEXT,
    metadata_source     TEXT NOT NULL DEFAULT 'local',
    metadata_locked     INTEGER NOT NULL DEFAULT 0 CHECK (metadata_locked IN (0, 1)),
    folder_watched_hint INTEGER NOT NULL DEFAULT 0 CHECK (folder_watched_hint IN (0, 1)),
    has_online_files    INTEGER NOT NULL DEFAULT 1 CHECK (has_online_files IN (0, 1)),
    added_at            INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at          INTEGER NOT NULL DEFAULT (unixepoch())
);

INSERT INTO media_items_new (
    id, kind, canonical_key, title, original_title, sort_title,
    artist_or_author, collection_name, release_year, overview,
    genres_json, studios_json, external_ids_json, poster_path, backdrop_path, logo_path,
    metadata_source, metadata_locked, folder_watched_hint, has_online_files, added_at, updated_at
)
SELECT
    id, kind, canonical_key, title, original_title, sort_title,
    NULL, NULL, release_year, overview,
    genres_json, studios_json, external_ids_json, poster_path, backdrop_path, logo_path,
    metadata_source, metadata_locked, 0, has_online_files, added_at, updated_at
FROM media_items;

DROP TABLE media_items;
ALTER TABLE media_items_new RENAME TO media_items;

CREATE INDEX IF NOT EXISTS idx_media_items_kind_added
    ON media_items (kind, added_at DESC);
CREATE INDEX IF NOT EXISTS idx_media_items_sort_title
    ON media_items (sort_title);
CREATE INDEX IF NOT EXISTS idx_media_items_artist
    ON media_items (artist_or_author);
CREATE INDEX IF NOT EXISTS idx_media_items_collection
    ON media_items (collection_name);

-- ============================================================================
-- 3. Extend media_files for RAW+JPEG companion preview, tracks, discs & extra metadata
-- ============================================================================
ALTER TABLE media_files ADD COLUMN media_role TEXT NOT NULL DEFAULT 'primary';
ALTER TABLE media_files ADD COLUMN companion_preview_path TEXT;
ALTER TABLE media_files ADD COLUMN companion_preview_size INTEGER;
ALTER TABLE media_files ADD COLUMN track_number INTEGER;
ALTER TABLE media_files ADD COLUMN disc_number INTEGER;
ALTER TABLE media_files ADD COLUMN extra_meta_json TEXT NOT NULL DEFAULT '{}';

-- ============================================================================
-- 4. Extend watch_progress for E-Book locators (EPUB CFI / page) & percent
-- ============================================================================
ALTER TABLE watch_progress ADD COLUMN locator TEXT;
ALTER TABLE watch_progress ADD COLUMN progress_percent REAL;

-- ============================================================================
-- 5. Rebuild FTS5 index including artist_or_author and collection_name
-- ============================================================================
CREATE VIRTUAL TABLE media_items_fts USING fts5(
    media_item_id UNINDEXED,
    title,
    original_title,
    artist_or_author,
    collection_name,
    overview,
    tokenize = 'unicode61 remove_diacritics 2'
);

INSERT INTO media_items_fts (media_item_id, title, original_title, artist_or_author, collection_name, overview)
SELECT id, title, COALESCE(original_title, ''), COALESCE(artist_or_author, ''), COALESCE(collection_name, ''), COALESCE(overview, '')
FROM media_items;

CREATE TRIGGER trg_media_items_fts_insert
AFTER INSERT ON media_items BEGIN
    INSERT INTO media_items_fts (media_item_id, title, original_title, artist_or_author, collection_name, overview)
    VALUES (
        NEW.id, NEW.title, COALESCE(NEW.original_title, ''),
        COALESCE(NEW.artist_or_author, ''), COALESCE(NEW.collection_name, ''), COALESCE(NEW.overview, '')
    );
END;

CREATE TRIGGER trg_media_items_fts_update
AFTER UPDATE OF title, original_title, artist_or_author, collection_name, overview ON media_items BEGIN
    DELETE FROM media_items_fts WHERE media_item_id = OLD.id;
    INSERT INTO media_items_fts (media_item_id, title, original_title, artist_or_author, collection_name, overview)
    VALUES (
        NEW.id, NEW.title, COALESCE(NEW.original_title, ''),
        COALESCE(NEW.artist_or_author, ''), COALESCE(NEW.collection_name, ''), COALESCE(NEW.overview, '')
    );
END;

CREATE TRIGGER trg_media_items_fts_delete
AFTER DELETE ON media_items BEGIN
    DELETE FROM media_items_fts WHERE media_item_id = OLD.id;
END;

PRAGMA foreign_keys = ON;
