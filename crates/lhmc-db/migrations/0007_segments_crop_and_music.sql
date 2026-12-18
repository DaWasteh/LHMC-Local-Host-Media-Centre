-- LHMC Migration 0007: Skip segments (Intro/Recap/Outro/Credits) + Black-bar crop analysis cache

CREATE TABLE IF NOT EXISTS media_segments (
    id TEXT PRIMARY KEY,
    media_file_id TEXT NOT NULL REFERENCES media_files(id) ON DELETE CASCADE,
    segment_type TEXT NOT NULL CHECK (segment_type IN ('recap', 'intro', 'outro', 'credits')),
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    source TEXT NOT NULL DEFAULT 'auto',
    confidence REAL NOT NULL DEFAULT 0.85,
    label TEXT,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_media_segments_file
    ON media_segments(media_file_id, start_ms ASC);

CREATE TABLE IF NOT EXISTS media_video_analysis (
    media_file_id TEXT PRIMARY KEY REFERENCES media_files(id) ON DELETE CASCADE,
    video_width INTEGER,
    video_height INTEGER,
    crop_w INTEGER,
    crop_h INTEGER,
    crop_x INTEGER,
    crop_y INTEGER,
    crop_detected_at INTEGER,
    segments_analyzed_at INTEGER
);
