-- Legacy API switches (issue #94): one row per group or endpoint flag the user changed. A missing row means the
-- default from the catalogue in code; ids the running release doesn't know are ignored (and logged), never served.
CREATE TABLE ns_legacy_flags (
    id         TEXT    PRIMARY KEY CHECK (length(id) BETWEEN 1 AND 64),
    enabled    INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    changed_at INTEGER NOT NULL CHECK (changed_at >= 0),                      -- epoch ms UTC (ADR 0006 §2)
    changed_by TEXT    NOT NULL CHECK (length(changed_by) BETWEEN 1 AND 256)  -- actor reference, as #161 names it
) STRICT, WITHOUT ROWID;
