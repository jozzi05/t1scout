-- Glucose entries (ADR 0006 §2, #126). Instants are epoch ms UTC.
-- Secondary indexes (modified_at, measured_at, kind + measured_at) arrive with the first query that uses them (126.4).
CREATE TABLE entries (
    id                BLOB    PRIMARY KEY CHECK (length(id) = 16),                       -- UUID v7
    modified_at       INTEGER CHECK (modified_at BETWEEN 0 AND 253402300799999),         -- srvModified; NULL only for imports (mig-doc-002)
    server_created_at INTEGER CHECK (server_created_at BETWEEN 0 AND 253402300799999),   -- srvCreated
    deleted_at        INTEGER CHECK (deleted_at BETWEEN 0 AND 253402300799999),          -- isValid = deleted_at IS NULL
    measured_at       INTEGER NOT NULL CHECK (measured_at BETWEEN -377705023201000 AND 253402207200999), -- date (KD-8 range)
    utc_offset_min    INTEGER CHECK (utc_offset_min BETWEEN -1440 AND 1440),             -- utcOffset
    kind              TEXT    CHECK (kind IN ('sgv', 'mbg', 'cal', 'other')),            -- type; NULL = untyped (v1-entries-011)
    sgv_mgdl          REAL    CHECK (abs(sgv_mgdl) <= 1.7976931348623157e308),           -- sgv (mg/dL, ADR §5)
    mbg_mgdl          REAL    CHECK (abs(mbg_mgdl) <= 1.7976931348623157e308),           -- mbg
    direction         TEXT    CHECK (direction IN ('TripleUp', 'DoubleUp', 'SingleUp', 'FortyFiveUp', 'Flat',
                                 'FortyFiveDown', 'SingleDown', 'DoubleDown', 'TripleDown', 'NONE',
                                 'NOT COMPUTABLE', 'RATE OUT OF RANGE', 'other')),
    trend             INTEGER,                                                           -- trend (GDH)
    trend_rate        REAL    CHECK (abs(trend_rate) <= 1.7976931348623157e308),         -- trendRate
    delta             REAL    CHECK (abs(delta) <= 1.7976931348623157e308),
    noise             INTEGER,
    raw_filtered      REAL    CHECK (abs(raw_filtered) <= 1.7976931348623157e308),       -- filtered
    raw_unfiltered    REAL    CHECK (abs(raw_unfiltered) <= 1.7976931348623157e308),     -- unfiltered
    rssi              INTEGER,
    device            TEXT    CHECK (length(device) <= 1024),
    cal_slope         REAL    CHECK (abs(cal_slope) <= 1.7976931348623157e308),          -- slope
    cal_intercept     REAL    CHECK (abs(cal_intercept) <= 1.7976931348623157e308),      -- intercept
    cal_scale         REAL    CHECK (abs(cal_scale) <= 1.7976931348623157e308),          -- scale
    is_calibration    INTEGER CHECK (is_calibration IN (0, 1))                           -- isCalibration
) STRICT;
