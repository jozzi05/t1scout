-- Treatments (ADR 0006 §2, #127). Instants are epoch ms UTC. Text caps are character counts (BoundedText).
-- The read indexes (occurred_at, modified_at) arrive with the first query that uses them (#127).
-- Sort/keyset indexes end in the unique core id (#134 query-engine review; review-rust.md Storage rule "Keyset keys end in a unique column").
-- No non-empty CHECKs: event_type, notes and author may be "" (Nightscout keeps them). Equality on TEXT is NUL-safe;
-- length() stops at the first NUL, so the Rust types (stricter) are the guard for every length cap.
CREATE TABLE treatments (
    id                BLOB    PRIMARY KEY CHECK (length(id) = 16),                        -- UUID v7
    modified_at       INTEGER CHECK (modified_at BETWEEN 0 AND 253402300799999),          -- srvModified; NULL only for imports
    server_created_at INTEGER CHECK (server_created_at BETWEEN 0 AND 253402300799999),    -- srvCreated
    deleted_at        INTEGER CHECK (deleted_at BETWEEN 0 AND 253402300799999),           -- isValid = deleted_at IS NULL
    occurred_at       INTEGER NOT NULL CHECK (occurred_at BETWEEN -377705023201000 AND 253402207200999), -- created_at (KD-8)
    utc_offset_min    INTEGER CHECK (utc_offset_min BETWEEN -1440 AND 1440),              -- utcOffset
    event_type        TEXT    CHECK (length(event_type) <= 1024),                         -- free text; NULL = missing (v1-treatments-030)
    insulin           REAL    CHECK (abs(insulin) <= 1.7976931348623157e308),             -- NULL when absent (v1-treatments-007)
    carbs             REAL    CHECK (abs(carbs) <= 1.7976931348623157e308),               -- NULL when absent (v1-treatments-007)
    fat               REAL    CHECK (abs(fat) <= 1.7976931348623157e308),
    protein           REAL    CHECK (abs(protein) <= 1.7976931348623157e308),
    duration_min      REAL    CHECK (abs(duration_min) <= 1.7976931348623157e308),        -- duration (minutes; 0 kept, v1-treatments-025)
    rate              REAL    CHECK (abs(rate) <= 1.7976931348623157e308),
    percent           REAL    CHECK (abs(percent) <= 1.7976931348623157e308),
    absolute          REAL    CHECK (abs(absolute) <= 1.7976931348623157e308),
    relative          REAL    CHECK (abs(relative) <= 1.7976931348623157e308),            -- cast by v1-treatments-024
    notes             TEXT    CHECK (length(notes) <= 16384),
    author            TEXT    CHECK (length(author) <= 1024),                             -- enteredBy
    glucose           REAL    CHECK (abs(glucose * 18.0) <= 1.7976931348623157e308),      -- in glucose_unit (ADR §5)
    glucose_unit      TEXT    CHECK (glucose_unit IN ('mg/dL', 'mmol/L')),                -- pinned at write (ADR §5)
    glucose_source    TEXT    CHECK (length(glucose_source) <= 1024),                     -- glucoseType
    target_top        REAL    CHECK (abs(target_top * 18.0) <= 1.7976931348623157e308),   -- targetTop; Nightscout v1 values are mg/dL (T15)
    target_bottom     REAL    CHECK (abs(target_bottom * 18.0) <= 1.7976931348623157e308),
    target_unit       TEXT    CHECK (target_unit IN ('mg/dL', 'mmol/L')),                -- v1 writes pin mg/dL; v3/import may store mmol/L
    profile_name      TEXT    CHECK (length(profile_name) <= 256),                        -- profile
    CHECK ((glucose IS NULL) = (glucose_unit IS NULL)),
    CHECK ((target_top IS NULL AND target_bottom IS NULL) = (target_unit IS NULL))
) STRICT;
-- find_keys (rules P/3/4 of v1-treatments-027): `event_type IS ? AND occurred_at = ?` (IS can use an index).
-- Trailing `id` does not avoid the temp B-tree for `ORDER BY t.id`; the column is kept so later keyset sorts end in
-- the unique core id.
CREATE INDEX treatments_event_type_occurred_at ON treatments(event_type, occurred_at, id);
