-- Profile child tables (ADR 0006 §2, #129b). STRICT, WITHOUT ROWID: the composite PK is the clustering key, and the
-- PK prefix is the child FK index (ADR 0006 §2). No extra FK indexes. Position keeps caller order (KD-10).
CREATE TABLE profile_store (
    profile_id BLOB    NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    position   INTEGER NOT NULL CHECK (position >= 0),
    name       TEXT    NOT NULL CHECK (length(name) <= 256),
    units      TEXT    NOT NULL CHECK (units IN ('mg/dL', 'mmol/L')), -- pinned at write (ADR §5)
    dia        REAL    CHECK (dia IS NULL OR abs(dia) <= 1.7976931348623157e308),
    carbs_hr   REAL    CHECK (carbs_hr IS NULL OR abs(carbs_hr) <= 1.7976931348623157e308),
    delay      REAL    CHECK (delay IS NULL OR abs(delay) <= 1.7976931348623157e308),
    timezone   TEXT    CHECK (timezone IS NULL OR length(timezone) <= 1024),
    PRIMARY KEY (profile_id, position),
    UNIQUE (profile_id, name)
) STRICT, WITHOUT ROWID;
-- ADR 0006 §2 child FK index = PK prefix (profile_id, …)

CREATE TABLE profile_schedule (
    profile_id     BLOB    NOT NULL,
    store_position INTEGER NOT NULL,
    kind           TEXT    NOT NULL CHECK (kind IN ('basal', 'carbratio', 'sens', 'target_low', 'target_high')),
    position       INTEGER NOT NULL CHECK (position >= 0),
    seconds        INTEGER NOT NULL CHECK (seconds BETWEEN 0 AND 86399),
    value          REAL    NOT NULL,
    PRIMARY KEY (profile_id, store_position, kind, position),
    FOREIGN KEY (profile_id, store_position) REFERENCES profile_store(profile_id, position) ON DELETE CASCADE,
    -- Glucose range only on sens / target_low / target_high; basal (U/h) and carbratio (g/U) are never converted.
    CHECK (kind IN ('basal', 'carbratio') OR abs(value * 18.0) <= 1.7976931348623157e308)
) STRICT, WITHOUT ROWID;
-- ADR 0006 §2 child FK index = PK prefix (profile_id, store_position, …)
