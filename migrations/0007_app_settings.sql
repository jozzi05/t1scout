-- App settings (ADR 0006 §2, #131): documents apps keep in the v3 `settings` collection.
-- Instants are epoch ms UTC. `app_key` is non-empty (`<> ''`, NUL-safe) and at most 1 024 characters.
-- SQLite's `length()` stops at the first NUL, so Rust `AppKey` is the stricter guard.
-- The `app_key` index arrives with the first query that uses it.
CREATE TABLE app_settings (
    id                BLOB    PRIMARY KEY CHECK (length(id) = 16),
    modified_at       INTEGER CHECK (modified_at BETWEEN 0 AND 253402300799999),
    server_created_at INTEGER CHECK (server_created_at BETWEEN 0 AND 253402300799999),
    deleted_at        INTEGER CHECK (deleted_at BETWEEN 0 AND 253402300799999),
    app_key           TEXT    NOT NULL CHECK (app_key <> '' AND length(app_key) <= 1024)
) STRICT;
