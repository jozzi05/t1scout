-- Nightscout-only fields of app settings (ADR 0006 §2, #131). Dropped with the Nightscout layer.
-- `identifier` NULL means the field is absent or JSON null. Empty string is stored as sent.
-- Non-empty checks are `x <> ''`: SQLite's length() counts only the characters before the first NUL.
CREATE TABLE ns_app_settings (
    app_settings_id BLOB PRIMARY KEY REFERENCES app_settings(id) ON DELETE CASCADE,
    ns_id           TEXT NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    id_kind         INTEGER NOT NULL CHECK (id_kind IN (0, 1)),
    -- length() and GLOB stop at the first NUL; octet_length keeps ns_id_match equal to ids::ns_id_lookup_key.
    ns_id_match     TEXT GENERATED ALWAYS AS (CASE WHEN length(ns_id) = 24 AND octet_length(ns_id) = 24
                          AND ns_id NOT GLOB '*[^0-9a-fA-F]*' THEN lower(ns_id) ELSE ns_id END) VIRTUAL,
    identifier      TEXT CHECK (length(identifier) <= 1024),
    subject         TEXT CHECK (length(subject) <= 256),
    modified_by     TEXT CHECK (length(modified_by) <= 256),
    app             TEXT CHECK (length(app) <= 1024),
    is_read_only    INTEGER CHECK (is_read_only IN (0, 1)),
    read_only       INTEGER CHECK (read_only IN (0, 1)),
    readonly        INTEGER CHECK (readonly IN (0, 1)),
    extra           BLOB CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')),
    CHECK (id_kind = 1 OR (length(ns_id) = 24 AND octet_length(ns_id) = 24 AND ns_id NOT GLOB '*[^0-9a-f]*'))
) STRICT;
CREATE UNIQUE INDEX ns_app_settings_ns_id ON ns_app_settings(ns_id_match);
CREATE INDEX ns_app_settings_identifier ON ns_app_settings(identifier);
