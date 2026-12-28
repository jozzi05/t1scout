-- Nightscout-only fields of activity (ADR 0006 §2, #132). Dropped with the Nightscout layer.
-- Non-empty checks are `x <> ''` (NUL-safe).
-- Columns: only what a client, a recorded case, or a lookup in this slice uses.
-- identifier, timeStamp, class, timestamp, subject / modifiedBy / app / isReadOnly /
-- readOnly / readonly round-trip in extra. Dataset identifier is v1-activity-022.
-- created_at_text is omitted: no client relies on the created_at spelling (ADR 0006).
-- No identifier index: lookups in this slice are by ns_id_match only.
CREATE TABLE ns_activity (
    activity_id   BLOB    PRIMARY KEY REFERENCES activity(id) ON DELETE CASCADE,
    ns_id         TEXT    NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    id_kind       INTEGER NOT NULL CHECK (id_kind IN (0, 1)),
    ns_id_match   TEXT    GENERATED ALWAYS AS (CASE WHEN length(ns_id) = 24 AND octet_length(ns_id) = 24
                              AND ns_id NOT GLOB '*[^0-9a-fA-F]*' THEN lower(ns_id) ELSE ns_id END) VIRTUAL,
    extra         BLOB    CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')),
    CHECK (id_kind = 1 OR (length(ns_id) = 24 AND octet_length(ns_id) = 24 AND ns_id NOT GLOB '*[^0-9a-f]*'))
) STRICT;
CREATE UNIQUE INDEX ns_activity_ns_id ON ns_activity(ns_id_match);
