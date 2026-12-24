-- Roles, tokens and assignments (ADR 0005 §2, #140). Identity only: no token secret (that is #146).
-- Parent tables `tokens` and `roles` are final: later work is a nullable ADD COLUMN or a child table.
-- Rebuilding an FK parent in a sqlx migration is unsafe (PRAGMA foreign_keys is a no-op inside the
-- migration transaction, and DROP TABLE fires ON DELETE on children).
-- Non-empty names are `name <> ''`: SQLite's length() counts only characters before the first NUL.
-- Rust rejects blank names, control characters, zero-width / invisible characters and bidi
-- controls; the CHECK is the storage backstop.
-- No seed rows. Templates are compiled in and never inserted.

CREATE TABLE tokens (
    id         BLOB    PRIMARY KEY CHECK (length(id) = 16),                 -- UUID v7
    name       TEXT    NOT NULL CHECK (name <> '' AND length(name) <= 256),
    notes      TEXT    CHECK (length(notes) <= 16384),
    created_at INTEGER CHECK (created_at BETWEEN 0 AND 253402300799999)     -- NULL = imported without one
) STRICT;

CREATE TABLE roles (
    id                   BLOB    PRIMARY KEY CHECK (length(id) = 16),
    name                 TEXT    NOT NULL UNIQUE CHECK (name <> '' AND length(name) <= 256), -- BINARY
    origin               TEXT    NOT NULL CHECK (origin IN ('t1scout', 'client', 'migration')),
    created_by_token_id  BLOB    REFERENCES tokens(id) ON DELETE SET NULL
                                 CHECK (created_by_token_id IS NULL OR length(created_by_token_id) = 16),
    notes                TEXT    CHECK (length(notes) <= 16384),
    created_at           INTEGER CHECK (created_at BETWEEN 0 AND 253402300799999),
    CHECK (created_by_token_id IS NULL OR origin = 'client')
) STRICT;

-- FK parent delete / SET NULL looks up roles by the creating token.
CREATE INDEX roles_created_by_token_id ON roles(created_by_token_id);

CREATE TABLE role_permissions (
    role_id    BLOB NOT NULL REFERENCES roles(id) ON DELETE CASCADE CHECK (length(role_id) = 16),
    permission TEXT NOT NULL CHECK (permission IN (
        'entries:read', 'entries:create', 'entries:update', 'entries:delete',
        'treatments:read', 'treatments:create', 'treatments:update', 'treatments:delete',
        'devicestatus:read', 'devicestatus:create', 'devicestatus:update', 'devicestatus:delete',
        'profile:read', 'profile:create', 'profile:update', 'profile:delete',
        'food:read', 'food:create', 'food:update', 'food:delete',
        'activity:read', 'activity:create', 'activity:update', 'activity:delete',
        'app-settings:read', 'app-settings:list', 'app-settings:create', 'app-settings:update',
        'app-settings:delete',
        'status:read',
        'alarms:ack',
        'site-settings:read', 'site-settings:update',
        'tokens:read', 'tokens:create', 'tokens:update', 'tokens:delete',
        'roles:read', 'roles:create', 'roles:update', 'roles:delete',
        'users:read', 'users:create', 'users:update', 'users:delete',
        'audit-log:read',
        'import:run'
    )),
    PRIMARY KEY (role_id, permission)
) STRICT, WITHOUT ROWID;

CREATE TABLE token_role_assignments (
    token_id BLOB    NOT NULL REFERENCES tokens(id) ON DELETE CASCADE CHECK (length(token_id) = 16),
    role_id  BLOB    NOT NULL REFERENCES roles(id) ON DELETE CASCADE CHECK (length(role_id) = 16),
    origin   TEXT    NOT NULL CHECK (origin IN ('t1scout', 'client', 'migration')),
    position INTEGER NOT NULL CHECK (position >= 0),
    PRIMARY KEY (token_id, role_id),
    UNIQUE (token_id, position)
) STRICT, WITHOUT ROWID;

-- ON DELETE CASCADE from roles looks up assignments by role_id (ADR 0006 child FKs indexed).
CREATE INDEX token_role_assignments_role_id ON token_role_assignments(role_id);
