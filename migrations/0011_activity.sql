-- Activity (ADR 0006 §2, #132). Instants are epoch ms UTC. Text caps are character counts (BoundedText).
-- The read index (occurred_at, id) arrives with the first query that uses it (#132b).
-- No modified_at index: no query in this slice uses it. PK autoindex only.
-- No non-empty CHECKs: kind and author may be "" (Nightscout keeps them). Equality on TEXT is NUL-safe;
-- length() stops at the first NUL, so the Rust types (stricter) are the guard for every length cap.
CREATE TABLE activity (
    id                BLOB    PRIMARY KEY CHECK (length(id) = 16),                        -- UUID v7
    modified_at       INTEGER CHECK (modified_at BETWEEN 0 AND 253402300799999),          -- srvModified; NULL only for imports
    server_created_at INTEGER CHECK (server_created_at BETWEEN 0 AND 253402300799999),    -- srvCreated
    deleted_at        INTEGER CHECK (deleted_at BETWEEN 0 AND 253402300799999),           -- isValid = deleted_at IS NULL
    occurred_at       INTEGER NOT NULL CHECK (occurred_at BETWEEN -377705023201000 AND 253402207200999), -- created_at (KD-8)
    kind              TEXT    CHECK (length(kind) <= 1024),                               -- type; free text
    bpm               REAL    CHECK (abs(bpm) <= 1.7976931348623157e308),
    steps             REAL    CHECK (abs(steps) <= 1.7976931348623157e308),
    accuracy          REAL    CHECK (abs(accuracy) <= 1.7976931348623157e308),
    heartrate         REAL    CHECK (abs(heartrate) <= 1.7976931348623157e308),
    author            TEXT    CHECK (length(author) <= 1024)                              -- enteredBy
) STRICT;
