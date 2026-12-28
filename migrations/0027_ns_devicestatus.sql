-- Nightscout-only fields of device status (ADR 0006 §2). Dropped with the Nightscout layer.
-- original is the complete document after parse, caps and predBGs truncation (KD-42).
-- Index only ns_id_match: skip lookup and get-by-id. identifier waits for the v3 slice.
-- Non-empty checks are `x <> ''` (NUL-safe).
CREATE TABLE ns_devicestatus (
    devicestatus_id   BLOB    PRIMARY KEY REFERENCES devicestatus(id) ON DELETE CASCADE,
    ns_id             TEXT    NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    id_kind           INTEGER NOT NULL CHECK (id_kind IN (0, 1)),
    ns_id_match       TEXT    GENERATED ALWAYS AS (CASE WHEN length(ns_id) = 24 AND octet_length(ns_id) = 24
                                  AND ns_id NOT GLOB '*[^0-9a-fA-F]*' THEN lower(ns_id) ELSE ns_id END) VIRTUAL,
    identifier        TEXT    CHECK (length(identifier) <= 1024),
    subject           TEXT    CHECK (length(subject) <= 256),
    modified_by       TEXT    CHECK (length(modified_by) <= 256),
    app               TEXT    CHECK (length(app) <= 1024),
    is_read_only      INTEGER CHECK (is_read_only IN (0, 1)),
    read_only         INTEGER CHECK (read_only IN (0, 1)),
    readonly          INTEGER CHECK (readonly IN (0, 1)),
    uploader_battery  INTEGER,
    original          BLOB    NOT NULL CHECK (json_valid(original, 8) AND json_type(original) = 'object'),
    CHECK (id_kind = 1 OR (length(ns_id) = 24 AND octet_length(ns_id) = 24 AND ns_id NOT GLOB '*[^0-9a-f]*'))
) STRICT;
CREATE UNIQUE INDEX ns_devicestatus_ns_id ON ns_devicestatus(ns_id_match);
