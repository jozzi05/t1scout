-- Nightscout-only fields of profile stores and schedule items (ADR 0006 §2, #129d).
-- Dropped with the Nightscout layer. Optional 1:1 with the core child row.
-- extra can be large: rowid tables. PK is the FK index. No extra indexes.
-- No backfill: no production writer of ns_profile exists yet.
CREATE TABLE ns_profile_store (
    profile_id     BLOB    NOT NULL,
    position       INTEGER NOT NULL CHECK (position >= 0),
    units_text     TEXT    CHECK (units_text IS NULL OR length(units_text) <= 1024),
    dia_text       TEXT    CHECK (dia_text IS NULL OR length(dia_text) <= 1024),
    carbs_hr_text  TEXT    CHECK (carbs_hr_text IS NULL OR length(carbs_hr_text) <= 1024),
    delay_text     TEXT    CHECK (delay_text IS NULL OR length(delay_text) <= 1024),
    extra          BLOB    CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')),
    PRIMARY KEY (profile_id, position),
    FOREIGN KEY (profile_id, position)
        REFERENCES profile_store(profile_id, position) ON DELETE CASCADE
) STRICT;

CREATE TABLE ns_profile_schedule (
    profile_id            BLOB    NOT NULL,
    store_position        INTEGER NOT NULL,
    kind                  TEXT    NOT NULL CHECK (kind IN ('basal','carbratio','sens','target_low','target_high')),
    position              INTEGER NOT NULL CHECK (position >= 0),
    time_text             TEXT    CHECK (time_text IS NULL OR length(time_text) <= 1024),
    value_text            TEXT    CHECK (value_text IS NULL OR length(value_text) <= 1024),
    time_as_seconds_text  TEXT    CHECK (time_as_seconds_text IS NULL OR length(time_as_seconds_text) <= 1024),
    extra                 BLOB    CHECK (extra IS NULL OR (json_valid(extra, 8) AND json_type(extra) = 'object')),
    PRIMARY KEY (profile_id, store_position, kind, position),
    FOREIGN KEY (profile_id, store_position, kind, position)
        REFERENCES profile_schedule(profile_id, store_position, kind, position) ON DELETE CASCADE
) STRICT;
