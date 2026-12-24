-- Device status (ADR 0006 §2, #128). Instants are epoch ms UTC. Text caps are character counts (BoundedText).
-- The parent has no secondary index until the first query that uses one (#128.3). Child tables are presence-only:
-- a row exists when that subtree object was stored. Nested documented fields are not modelled in core yet (#128).
-- length() stops at the first NUL, so the Rust types (stricter) are the guard for every length cap.
CREATE TABLE devicestatus (
    id                BLOB    PRIMARY KEY CHECK (length(id) = 16),                        -- UUID v7
    modified_at       INTEGER CHECK (modified_at BETWEEN 0 AND 253402300799999),          -- srvModified; NULL only for imports
    server_created_at INTEGER CHECK (server_created_at BETWEEN 0 AND 253402300799999),    -- srvCreated
    deleted_at        INTEGER CHECK (deleted_at BETWEEN 0 AND 253402300799999),           -- isValid = deleted_at IS NULL
    recorded_at       INTEGER NOT NULL CHECK (recorded_at BETWEEN -377705023201000 AND 253402207200999), -- created_at (KD-8)
    utc_offset_min    INTEGER CHECK (utc_offset_min BETWEEN -1440 AND 1440),              -- utcOffset
    device            TEXT    CHECK (length(device) <= 1024)
) STRICT;

CREATE TABLE devicestatus_uploader (
    parent_id BLOB PRIMARY KEY REFERENCES devicestatus(id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE TABLE devicestatus_pump (
    parent_id BLOB PRIMARY KEY REFERENCES devicestatus(id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE TABLE devicestatus_loop (
    parent_id BLOB PRIMARY KEY REFERENCES devicestatus(id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE TABLE devicestatus_openaps (
    parent_id BLOB PRIMARY KEY REFERENCES devicestatus(id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
