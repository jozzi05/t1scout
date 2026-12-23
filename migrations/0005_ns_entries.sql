-- Nightscout-only fields of entries (ADR 0006 §2, #126). Dropped with the Nightscout layer.
-- Lookups by identifier, client id and dateString add their own (partial) indexes in 126.2 / 126.4.
-- Non-empty checks are `x <> ''`: SQLite's length() counts only the characters before the first NUL.
CREATE TABLE ns_entries (
    entry_id       BLOB    PRIMARY KEY REFERENCES entries(id) ON DELETE CASCADE,
    ns_id          TEXT    NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024), -- _id: ObjectId lowercase hex, else as sent
    id_kind        INTEGER NOT NULL CHECK (id_kind IN (0, 1)),                     -- 0 ObjectId, 1 string
    -- length() and GLOB stop at the first NUL; octet_length keeps ns_id_match equal to ids::ns_id_lookup_key.
    ns_id_match    TEXT    GENERATED ALWAYS AS (CASE WHEN length(ns_id) = 24 AND octet_length(ns_id) = 24
                               AND ns_id NOT GLOB '*[^0-9a-fA-F]*' THEN lower(ns_id) ELSE ns_id END) VIRTUAL,
    identifier     TEXT    CHECK (length(identifier) <= 1024),                     -- not unique (mig-id-007)
    subject        TEXT    CHECK (length(subject) <= 256),
    modified_by    TEXT    CHECK (length(modified_by) <= 256),
    app            TEXT    CHECK (length(app) <= 1024),
    is_read_only   INTEGER CHECK (is_read_only IN (0, 1)),
    read_only      INTEGER CHECK (read_only IN (0, 1)),
    readonly       INTEGER CHECK (readonly IN (0, 1)),
    client_id      TEXT    CHECK (length(client_id) <= 1024),                      -- `id` (Trio T8)
    type_text      TEXT    CHECK (length(type_text) <= 1024),                      -- `type` as sent: dedup key (v1-entries-052)
    sys_time_at    INTEGER CHECK (sys_time_at BETWEEN -377705023201000 AND 253402207200999),    -- sysTime; NULL for v3 writes
    date_string_at INTEGER CHECK (date_string_at BETWEEN -377705023201000 AND 253402207200999), -- dateString instant
    direction_text TEXT    CHECK (length(direction_text) <= 1024),                 -- original text when direction = 'other'
    extra          BLOB    CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')), -- JSONB object, unknown fields only
    CHECK (id_kind = 1 OR (length(ns_id) = 24 AND octet_length(ns_id) = 24 AND ns_id NOT GLOB '*[^0-9a-f]*'))
) STRICT;
CREATE UNIQUE INDEX ns_entries_ns_id ON ns_entries(ns_id_match);
CREATE INDEX        ns_entries_dedup ON ns_entries(sys_time_at, type_text);
