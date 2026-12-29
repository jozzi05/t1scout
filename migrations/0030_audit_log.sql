-- Append-only audit log (#161). Insert-only: application code only INSERTs; BEFORE UPDATE/DELETE
-- triggers RAISE(ABORT). No foreign keys: a deleted token or role must not cascade into history.
-- No secondary index: reading the log is a later issue. Order is `id` (INTEGER PRIMARY KEY).
-- `at` is the store clock read before BEGIN IMMEDIATE, so it is not commit order.
-- Non-empty checks are `x <> ''` (NUL-safe). BLOB length() is bytes and NUL-safe.
CREATE TABLE audit_log (
    id            INTEGER PRIMARY KEY,
    at            INTEGER NOT NULL CHECK (at BETWEEN 0 AND 253402300799999),
    actor_kind    TEXT    NOT NULL CHECK (actor_kind IN (
                      'system', 'token', 'api_secret', 'anonymous', 'user')),
    actor_id      BLOB    CHECK (actor_id IS NULL OR length(actor_id) = 16),
    client_ip     TEXT    CHECK (client_ip IS NULL OR (client_ip <> '' AND length(client_ip) <= 45)),
    action        TEXT    NOT NULL CHECK (action IN (
                      'write', 'soft_delete', 'delete', 'delete_by_filter',
                      'create_role', 'set_role_permissions', 'delete_role',
                      'insert_token', 'assign_role', 'revoke_token',
                      'secret_enable', 'secret_disable', 'secret_rotate',
                      'reset_secret', 'token_copy_read',
                      'legacy_flag', 'settings_change',
                      'auth_failed', 'sign_in', 'import',
                      'key_rotate')),
    subject       TEXT    CHECK (subject IS NULL OR subject IN (
                      'entries', 'treatments', 'devicestatus', 'profile',
                      'food', 'activity', 'app_settings',
                      'roles', 'tokens', 'token_role_assignments',
                      'legacy_flags', 'token_secrets', 'keys')),
    document_ids  BLOB    CHECK (
                      document_ids IS NULL
                      OR (length(document_ids) > 0
                          AND length(document_ids) % 16 = 0)),
    count         INTEGER NOT NULL CHECK (count >= 1),
    target        TEXT    CHECK (target IS NULL OR (target <> '' AND length(target) <= 256)),
    CHECK (
        (actor_kind IN ('token', 'user') AND actor_id IS NOT NULL)
        OR (actor_kind IN ('system', 'api_secret', 'anonymous') AND actor_id IS NULL)
    ),
    CHECK (document_ids IS NULL OR length(document_ids) = 16 * count)
) STRICT;

CREATE TRIGGER audit_log_no_update
BEFORE UPDATE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log is insert-only');
END;

CREATE TRIGGER audit_log_no_delete
BEFORE DELETE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log is insert-only');
END;
