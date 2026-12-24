-- Nightscout-only fields of treatments (ADR 0006 §2). Dropped with the Nightscout layer.
-- Client ids aren't indexed: dedup reaches them by primary key after the core key lookup; the filters on `id`/`uuid`
-- (Trio T7, xDrip+ X5) add partial indexes with the first treatments query that uses them.
-- Non-empty checks are `x <> ''` (NUL-safe).
-- client_ids_numeric: bit 0 syncIdentifier, 1 id, 2 uuid, 3 NSCLIENT_ID. Set only by import when the source value
-- was a JSON number; the column then holds that number's JSON text. API writes leave the mask 0 (the v1 API
-- rejects non-string client ids). Rule 3 stays type-sensitive; rule 4 treats a set bit as a present id.
-- A set bit with a NULL id column is rejected: otherwise rule 4 would treat a missing id as present.
CREATE TABLE ns_treatments (
    treatment_id         BLOB    PRIMARY KEY REFERENCES treatments(id) ON DELETE CASCADE,
    ns_id                TEXT    NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    id_kind              INTEGER NOT NULL CHECK (id_kind IN (0, 1)),                    -- 0 ObjectId, 1 string
    ns_id_match          TEXT    GENERATED ALWAYS AS (CASE WHEN length(ns_id) = 24 AND octet_length(ns_id) = 24
                                     AND ns_id NOT GLOB '*[^0-9a-fA-F]*' THEN lower(ns_id) ELSE ns_id END) VIRTUAL,
    identifier           TEXT    CHECK (length(identifier) <= 1024),                    -- not unique (mig-id-007)
    subject              TEXT    CHECK (length(subject) <= 256),
    modified_by          TEXT    CHECK (length(modified_by) <= 256),
    app                  TEXT    CHECK (length(app) <= 1024),
    is_read_only         INTEGER CHECK (is_read_only IN (0, 1)),
    read_only            INTEGER CHECK (read_only IN (0, 1)),
    readonly             INTEGER CHECK (readonly IN (0, 1)),
    sync_identifier      TEXT    CHECK (length(sync_identifier) <= 1024),               -- syncIdentifier (Loop)
    client_id            TEXT    CHECK (length(client_id) <= 1024),                     -- id (Trio)
    client_uuid          TEXT    CHECK (length(client_uuid) <= 1024),                   -- uuid (xDrip+)
    nsclient_id          TEXT    CHECK (length(nsclient_id) <= 1024),                   -- NSCLIENT_ID
    client_ids_numeric   INTEGER NOT NULL DEFAULT 0 CHECK (client_ids_numeric BETWEEN 0 AND 15),
    pump_id              INTEGER,                                                       -- pumpId (v1-treatments-006)
    pump_serial          TEXT    CHECK (length(pump_serial) <= 1024),
    pump_type            TEXT    CHECK (length(pump_type) <= 1024),
    profile_plugin       TEXT    CHECK (length(profile_plugin) <= 1024),
    is_announcement      INTEGER CHECK (is_announcement IN (0, 1)),                     -- v1-treatments-026
    date_at              INTEGER CHECK (date_at BETWEEN -377705023201000 AND 253402207200999), -- `date`
    units_text           TEXT    CHECK (length(units_text) <= 1024),                    -- `units` as sent; NULL = absent
    pre_bolus_min        REAL    CHECK (abs(pre_bolus_min) <= 1.7976931348623157e308),  -- preBolus (v1-treatments-031)
    extra                BLOB    CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')),
    CHECK (id_kind = 1 OR (length(ns_id) = 24 AND octet_length(ns_id) = 24 AND ns_id NOT GLOB '*[^0-9a-f]*')),
    CHECK ((client_ids_numeric & 1) = 0 OR sync_identifier IS NOT NULL),
    CHECK ((client_ids_numeric & 2) = 0 OR client_id IS NOT NULL),
    CHECK ((client_ids_numeric & 4) = 0 OR client_uuid IS NOT NULL),
    CHECK ((client_ids_numeric & 8) = 0 OR nsclient_id IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX ns_treatments_ns_id      ON ns_treatments(ns_id_match);                               -- rule 2, legacy rule 1, get
CREATE INDEX        ns_treatments_identifier ON ns_treatments(identifier) WHERE identifier IS NOT NULL;  -- rule 1, get by UUID
