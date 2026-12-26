-- Slipstream SQLite schema (WAL mode).
-- Stores download history, per-host header/cookie presets, categories, and settings.

CREATE TABLE IF NOT EXISTS downloads (
    id                TEXT PRIMARY KEY NOT NULL,
    gid               TEXT,
    name              TEXT NOT NULL,
    url               TEXT NOT NULL,
    dir               TEXT NOT NULL,
    out_name          TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'waiting',
    category          TEXT NOT NULL DEFAULT 'other',
    total_bytes       INTEGER NOT NULL DEFAULT 0,
    completed_bytes   INTEGER NOT NULL DEFAULT 0,
    max_connections   INTEGER NOT NULL DEFAULT 16,
    error_message     TEXT,
    sha256_verified   INTEGER,
    referer           TEXT,
    user_agent        TEXT,
    headers_json      TEXT NOT NULL DEFAULT '[]',
    shrink_in_place   INTEGER NOT NULL DEFAULT 0,
    auto_extract      INTEGER NOT NULL DEFAULT 0,
    verify_sha256     INTEGER NOT NULL DEFAULT 0,
    expected_sha256   TEXT,
    is_torrent        INTEGER NOT NULL DEFAULT 0,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_downloads_status ON downloads(status);
CREATE INDEX IF NOT EXISTS idx_downloads_updated ON downloads(updated_at DESC);

CREATE TABLE IF NOT EXISTS host_rules (
    host              TEXT PRIMARY KEY NOT NULL,
    max_connections   INTEGER NOT NULL DEFAULT 16,
    user_agent        TEXT,
    referer           TEXT,
    cookies           TEXT,
    extra_headers_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS settings (
    key               TEXT PRIMARY KEY NOT NULL,
    value             TEXT NOT NULL
);
