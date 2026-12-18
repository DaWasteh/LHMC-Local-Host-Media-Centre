-- LHMC Migration 0006: Performance indexes for fast Home shelves, catalog sorting, and file lookups
-- Eliminates full table scans on media_items (20k+ rows) and correlated subqueries on media_files (170k+ rows).

CREATE INDEX IF NOT EXISTS idx_media_items_added_sort
    ON media_items(added_at DESC, sort_title ASC);

CREATE INDEX IF NOT EXISTS idx_media_items_kind_sort
    ON media_items(kind, sort_title ASC);

CREATE INDEX IF NOT EXISTS idx_media_items_kind_year_sort
    ON media_items(kind, release_year DESC, sort_title ASC);

CREATE INDEX IF NOT EXISTS idx_media_files_item_order
    ON media_files(media_item_id, availability, disc_number, track_number, relative_path);

CREATE INDEX IF NOT EXISTS idx_media_files_item_online
    ON media_files(media_item_id, availability);

ANALYZE;
