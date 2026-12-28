-- Typed device columns on the 128.1 presence child tables (ADR 0006 §2, #128).
-- ADD COLUMN only: existing presence rows keep parent_id; new nullable columns read as NULL;
-- enacted reads as 0 from the constant default. Tables stay STRICT, WITHOUT ROWID.
-- No secondary index: no query in this slice uses one.
-- length() stops at the first NUL, so BoundedText is the Rust guard for failure_reason.
ALTER TABLE devicestatus_uploader ADD COLUMN battery INTEGER;

ALTER TABLE devicestatus_pump ADD COLUMN reservoir REAL
    CHECK (reservoir IS NULL OR abs(reservoir) <= 1.7976931348623157e308);
ALTER TABLE devicestatus_pump ADD COLUMN battery_percent INTEGER;
ALTER TABLE devicestatus_pump ADD COLUMN clock_at INTEGER
    CHECK (clock_at IS NULL OR clock_at BETWEEN -377705023201000 AND 253402207200999);

ALTER TABLE devicestatus_openaps ADD COLUMN iob REAL
    CHECK (iob IS NULL OR abs(iob) <= 1.7976931348623157e308);

ALTER TABLE devicestatus_loop ADD COLUMN iob REAL
    CHECK (iob IS NULL OR abs(iob) <= 1.7976931348623157e308);
ALTER TABLE devicestatus_loop ADD COLUMN cob REAL
    CHECK (cob IS NULL OR abs(cob) <= 1.7976931348623157e308);
ALTER TABLE devicestatus_loop ADD COLUMN enacted INTEGER NOT NULL DEFAULT 0
    CHECK (enacted IN (0, 1));
ALTER TABLE devicestatus_loop ADD COLUMN enacted_at INTEGER
    CHECK (enacted_at IS NULL OR enacted_at BETWEEN -377705023201000 AND 253402207200999);
ALTER TABLE devicestatus_loop ADD COLUMN failure_reason TEXT
    CHECK (failure_reason IS NULL OR length(failure_reason) <= 16384);
