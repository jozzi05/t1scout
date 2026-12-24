-- Therapy profiles (ADR 0006 §2, #129a). Instants are epoch ms UTC. Text caps are character counts (BoundedText).
-- The recorded_at and modified_at indexes arrive with the first query that uses them.
-- Sort/keyset indexes end in the unique core id. `current` is the visible row with the newest valid_from, then id.
-- SQLite DESC already puts NULLs last; NULLS LAST in the query is documentation of that order.
-- No non-empty CHECKs: default_store may be "". Equality on TEXT is NUL-safe; length() stops at the first NUL, so
-- the Rust types (stricter) are the guard for every length cap.
CREATE TABLE profile (
    id                BLOB    PRIMARY KEY CHECK (length(id) = 16),                        -- UUID v7
    modified_at       INTEGER CHECK (modified_at BETWEEN 0 AND 253402300799999),          -- srvModified; NULL only for imports
    server_created_at INTEGER CHECK (server_created_at BETWEEN 0 AND 253402300799999),    -- srvCreated
    deleted_at        INTEGER CHECK (deleted_at BETWEEN 0 AND 253402300799999),           -- isValid = deleted_at IS NULL
    recorded_at       INTEGER NOT NULL CHECK (recorded_at BETWEEN -377705023201000 AND 253402207200999), -- created_at (KD-8)
    valid_from        INTEGER CHECK (valid_from BETWEEN -377705023201000 AND 253402207200999), -- startDate; NULL = missing
    default_store     TEXT    CHECK (length(default_store) <= 256),                       -- defaultProfile
    units             TEXT    NOT NULL CHECK (units IN ('mg/dL', 'mmol/L'))               -- pinned at write (ADR §5)
) STRICT;
-- current: visible rows, newest valid_from then id. Partial so a deleted newest row is skipped (v1-profile-008 at storage).
CREATE INDEX profile_visible_valid_from ON profile(valid_from, id) WHERE deleted_at IS NULL;
