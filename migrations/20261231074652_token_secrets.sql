-- Access token secrets (#146, ADR 0003, auth spec D2). One row per token created by t1scout; imported tokens have
-- none until the migration issue adds theirs, and a token without a row never resolves.
-- Holds only HMAC-SHA256 tags keyed with T1SCOUT_PEPPER (outside the database), never the token or a plain digest:
--   secret_tag = HMAC("t1scout/token/secret\0" || the token's part after its last '-')
--   sha1_tag   = HMAC("t1scout/token/sha1\0"   || SHA-1 of the whole token, 20 raw bytes)
-- Both are UNIQUE: each request does at most one indexed point lookup per presented value.
-- Revoking deletes the `tokens` row; this row and the token's assignments cascade.
CREATE TABLE token_secrets (
    token_id   BLOB PRIMARY KEY REFERENCES tokens(id) ON DELETE CASCADE CHECK (length(token_id) = 16),
    secret_tag BLOB NOT NULL UNIQUE CHECK (length(secret_tag) = 32),
    sha1_tag   BLOB NOT NULL UNIQUE CHECK (length(sha1_tag) = 32)
) STRICT, WITHOUT ROWID;
