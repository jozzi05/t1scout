-- Food (ADR 0006 §2, #130). Instants are epoch ms UTC. Text caps are character counts (BoundedText).
-- The occurred_at index arrives with the first query that uses it (v3 fallback lookup).
-- No non-empty CHECKs: kind, name, category, subcategory and unit may be "". Equality on TEXT is NUL-safe;
-- length() stops at the first NUL, so the Rust types (stricter) are the guard for every length cap.
-- food is an FK parent (ns_food); its NOT NULL/CHECKs are final; later changes are nullable ADD COLUMNs.
CREATE TABLE food (
    id                BLOB    PRIMARY KEY CHECK (length(id) = 16),
    modified_at       INTEGER CHECK (modified_at BETWEEN 0 AND 253402300799999),
    server_created_at INTEGER CHECK (server_created_at BETWEEN 0 AND 253402300799999),
    deleted_at        INTEGER CHECK (deleted_at BETWEEN 0 AND 253402300799999),
    occurred_at       INTEGER NOT NULL CHECK (occurred_at BETWEEN -377705023201000 AND 253402207200999), -- created_at; v1-food-022/023
    utc_offset_min    INTEGER CHECK (utc_offset_min BETWEEN -1440 AND 1440),              -- utcOffset; v3-common-060
    kind              TEXT    CHECK (length(kind) <= 1024),          -- type; AAPS RemoteFood; v1-food-002/003
    name              TEXT    CHECK (length(name) <= 1024),          -- AAPS RemoteFood; v1 example + dataset
    category          TEXT    CHECK (length(category) <= 1024),      -- AAPS RemoteFood; v1 example + dataset
    subcategory       TEXT    CHECK (length(subcategory) <= 1024),   -- AAPS RemoteFood; v1 example + dataset
    portion           REAL    CHECK (abs(portion) <= 1.7976931348623157e308), -- AAPS RemoteFood; v1 example + dataset
    unit              TEXT    CHECK (length(unit) <= 1024),          -- AAPS RemoteFood; v1 example + dataset
    carbs             REAL    CHECK (abs(carbs) <= 1.7976931348623157e308),  -- AAPS RemoteFood; v1 example + dataset
    fat               REAL    CHECK (abs(fat) <= 1.7976931348623157e308),    -- AAPS RemoteFood; v1 example + dataset
    protein           REAL    CHECK (abs(protein) <= 1.7976931348623157e308), -- AAPS RemoteFood; v1 example + dataset
    energy            REAL    CHECK (abs(energy) <= 1.7976931348623157e308), -- AAPS RemoteFood; v1 example + dataset
    gi                REAL    CHECK (abs(gi) <= 1.7976931348623157e308),     -- AAPS RemoteFood; v1 example
    hidden            INTEGER CHECK (hidden IN (0, 1)),              -- v1-food-002/005; mig-doc-014; dataset
    hide_after_use    INTEGER CHECK (hide_after_use IN (0, 1)),      -- v1-food-005; mig-doc-014; dataset
    position          INTEGER                                         -- v1-food-002/005; mig-doc-014; dataset; whole number; range = i64
) STRICT;
