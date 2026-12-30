-- Legacy API secret (auth spec D2, #142). At most one row. Holds only HMAC-SHA256 tags, keyed with T1SCOUT_PEPPER
-- (outside the database), over the SHA-1 and SHA-512 digests of the secret: never the secret or a plain digest,
-- so a copy of the database alone cannot authenticate.
-- Written on the first start that has API_SECRET or API_SECRET_FILE while this table is empty; later starts only
-- read it. Features never delete the row; host recovery (#162 `t1scout admin reset-secret`, by hand per
-- docs/deploy/docker.md until then) replaces it.
-- Later issues extend it with nullable columns (ALTER TABLE … ADD COLUMN, no rebuild): #171 rotation adds
-- previous_sha1_tag / previous_sha512_tag / previous_valid_until for the overlap window; #208 import adds
-- expires_at for legacy short secrets.
CREATE TABLE api_secret (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    sha1_tag   BLOB    NOT NULL CHECK (length(sha1_tag) = 32),
    sha512_tag BLOB    NOT NULL CHECK (length(sha512_tag) = 32),
    -- Epoch milliseconds, UTC.
    created_at INTEGER NOT NULL CHECK (created_at BETWEEN 0 AND 253402300799999)
) STRICT;
