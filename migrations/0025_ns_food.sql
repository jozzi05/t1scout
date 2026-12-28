-- Nightscout-only fields of food (ADR 0006 §2, #130). Dropped with the Nightscout layer.
-- `identifier` NULL means the field is absent or JSON null. Empty string is stored as sent:
-- "" is matched by find_one (_id fallback) and is not matched by identifyingFilter / dedup (b).
-- Non-empty checks are `x <> ''`: SQLite's length() counts only the characters before the first NUL.
CREATE TABLE ns_food (
    food_id        BLOB    PRIMARY KEY REFERENCES food(id) ON DELETE CASCADE,
    ns_id          TEXT    NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    id_kind        INTEGER NOT NULL CHECK (id_kind IN (0, 1)),                    -- 0 ObjectId, 1 string
    ns_id_match    TEXT    GENERATED ALWAYS AS (CASE WHEN length(ns_id) = 24 AND octet_length(ns_id) = 24
                               AND ns_id NOT GLOB '*[^0-9a-fA-F]*' THEN lower(ns_id) ELSE ns_id END) VIRTUAL,
    identifier     TEXT    CHECK (length(identifier) <= 1024),                    -- not unique (mig-id-007)
    date_at        INTEGER CHECK (date_at BETWEEN -377705023201000 AND 253402207200999), -- `date`
    app            TEXT    CHECK (length(app) <= 1024),
    subject        TEXT    CHECK (length(subject) <= 256),
    modified_by    TEXT    CHECK (length(modified_by) <= 256),
    is_read_only   INTEGER CHECK (is_read_only IN (0, 1)),
    read_only      INTEGER CHECK (read_only IN (0, 1)),
    readonly       INTEGER CHECK (readonly IN (0, 1)),
    extra          BLOB    CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')),
    CHECK (id_kind = 1 OR (length(ns_id) = 24 AND octet_length(ns_id) = 24 AND ns_id NOT GLOB '*[^0-9a-f]*'))
) STRICT;
CREATE UNIQUE INDEX ns_food_ns_id      ON ns_food(ns_id_match);
-- Identifier lookup for v3 addressing (v3-common-051). Partial: `=` implies IS NOT NULL.
CREATE INDEX        ns_food_identifier ON ns_food(identifier) WHERE identifier IS NOT NULL;
