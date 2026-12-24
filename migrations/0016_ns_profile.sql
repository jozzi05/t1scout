-- Nightscout-only fields of profile (ADR 0006 §2, #129). Dropped with the Nightscout layer.
-- Non-empty checks are `x <> ''`: SQLite's length() counts only the characters before the first NUL.
-- identifier is not unique (mig-id-007). No identifier index: no query in this slice uses it.
-- units_text: `units` as sent; NULL = absent. Output verbatim when not NULL, omitted when NULL.
CREATE TABLE ns_profile (
    profile_id    BLOB    PRIMARY KEY REFERENCES profile(id) ON DELETE CASCADE,
    ns_id         TEXT    NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    id_kind       INTEGER NOT NULL CHECK (id_kind IN (0, 1)),                    -- 0 ObjectId, 1 string
    -- length() and GLOB stop at the first NUL; octet_length keeps ns_id_match equal to ids::ns_id_lookup_key.
    ns_id_match   TEXT    GENERATED ALWAYS AS (CASE WHEN length(ns_id) = 24 AND octet_length(ns_id) = 24
                              AND ns_id NOT GLOB '*[^0-9a-fA-F]*' THEN lower(ns_id) ELSE ns_id END) VIRTUAL,
    identifier    TEXT    CHECK (length(identifier) <= 1024),
    subject       TEXT    CHECK (length(subject) <= 256),
    modified_by   TEXT    CHECK (length(modified_by) <= 256),
    app           TEXT    CHECK (length(app) <= 1024),
    is_read_only  INTEGER CHECK (is_read_only IN (0, 1)),
    read_only     INTEGER CHECK (read_only IN (0, 1)),
    readonly      INTEGER CHECK (readonly IN (0, 1)),
    units_text    TEXT    CHECK (length(units_text) <= 1024),                    -- `units` as sent; NULL = absent
    extra         BLOB    CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')),
    CHECK (id_kind = 1 OR (length(ns_id) = 24 AND octet_length(ns_id) = 24 AND ns_id NOT GLOB '*[^0-9a-f]*'))
) STRICT;
CREATE UNIQUE INDEX ns_profile_ns_id ON ns_profile(ns_id_match);
