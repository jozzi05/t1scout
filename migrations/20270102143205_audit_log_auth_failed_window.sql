-- #486: first and last attempt of an aggregated `auth_failed` row. Both NULL on every other action.
-- `last_at >= first_at` is NULL (accepted) when both are NULL.
ALTER TABLE audit_log ADD COLUMN first_at INTEGER
    CHECK (first_at IS NULL OR first_at BETWEEN 0 AND 253402300799999);
ALTER TABLE audit_log ADD COLUMN last_at INTEGER
    CHECK (last_at IS NULL OR last_at BETWEEN 0 AND 253402300799999)
    CHECK ((first_at IS NULL) = (last_at IS NULL))
    CHECK (last_at >= first_at)
    CHECK ((action = 'auth_failed') = (first_at IS NOT NULL));
