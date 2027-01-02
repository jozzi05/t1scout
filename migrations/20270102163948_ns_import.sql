-- Migration import engine (#203): run records, per-collection counters and checkpoints, the ledger of documents
-- migration wrote (mig-id-010) and the skip details of each run. Nightscout layer only: dropped with it.
-- No document values anywhere (mig-id-010, mig-rep-030). Non-empty checks are `x <> ''` (NUL-safe); BLOB
-- length() counts bytes. Every CHECK is enforced in Rust first.

-- One row per import attempt. `id` is AUTOINCREMENT, never reused: the append-only audit target names it
-- (`run <id> <source>`), also after a quiet run without writes deleted its own record.
CREATE TABLE ns_import_runs (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    state          TEXT    NOT NULL CHECK (state IN ('running', 'complete', 'cancelled', 'failed')),
    failure        TEXT    CHECK (failure IN ('unreachable', 'not_nightscout', 'wrong_credential',
                               'no_permission', 'unsupported_format', 'interrupted', 'internal')),
    source_kind    TEXT    NOT NULL CHECK (source_kind IN ('api', 'v1_json', 'mongoexport', 'mongodb')),
    -- Digest of the source's identity, compared on resume. Never reported or logged.
    source_key     BLOB    NOT NULL CHECK (length(source_key) = 32),
    fidelity       TEXT    NOT NULL CHECK (fidelity IN ('exact', 'api')),
    stamp_mode     TEXT    NOT NULL CHECK (stamp_mode IN ('verbatim', 'fresh')),
    site_units     TEXT    NOT NULL CHECK (site_units IN ('mg/dl', 'mmol')),
    source_version TEXT    CHECK (source_version <> '' AND length(source_version) <= 64),
    version_tested INTEGER NOT NULL CHECK (version_tested IN (0, 1)),
    quiet          INTEGER NOT NULL CHECK (quiet IN (0, 1)),
    -- The run's one `import` audit entry exists (read, then set, inside the transaction that writes it).
    audited        INTEGER NOT NULL DEFAULT 0 CHECK (audited IN (0, 1)),
    actor_kind     TEXT    NOT NULL CHECK (actor_kind IN ('system', 'token', 'api_secret', 'anonymous', 'user')),
    actor_id       BLOB    CHECK (actor_id IS NULL OR length(actor_id) = 16),
    started_at     INTEGER NOT NULL CHECK (started_at BETWEEN 0 AND 253402300799999),
    ended_at       INTEGER CHECK (ended_at BETWEEN 0 AND 253402300799999),
    CHECK ((state = 'running') = (ended_at IS NULL)),
    CHECK ((state = 'failed') = (failure IS NOT NULL)),
    CHECK (
        (actor_kind IN ('token', 'user') AND actor_id IS NOT NULL)
        OR (actor_kind IN ('system', 'api_secret', 'anonymous') AND actor_id IS NULL)
    )
) STRICT;
-- mig-run-003 in the database as well: at most one running row. Also the running-row lookup of `recover`.
CREATE UNIQUE INDEX ns_import_runs_running ON ns_import_runs(state) WHERE state = 'running';

-- Counters (mig-rep-011) and the source's checkpoint (mig-run-004) per run and collection, committed with the
-- batch they describe.
CREATE TABLE ns_import_collections (
    run_id       INTEGER NOT NULL REFERENCES ns_import_runs(id) ON DELETE CASCADE,
    collection   TEXT    NOT NULL CHECK (collection IN ('entries', 'treatments', 'devicestatus', 'profile',
                             'food', 'activity', 'settings')),
    checkpoint   TEXT    CHECK (length(checkpoint) <= 1024),
    done         INTEGER NOT NULL DEFAULT 0 CHECK (done IN (0, 1)),
    read         INTEGER NOT NULL DEFAULT 0 CHECK (read >= 0),
    inserted     INTEGER NOT NULL DEFAULT 0 CHECK (inserted >= 0),
    updated      INTEGER NOT NULL DEFAULT 0 CHECK (updated >= 0),
    unchanged    INTEGER NOT NULL DEFAULT 0 CHECK (unchanged >= 0),
    skipped      INTEGER NOT NULL DEFAULT 0 CHECK (skipped >= 0),
    conflicts    INTEGER NOT NULL DEFAULT 0 CHECK (conflicts >= 0),
    -- Among the documents written (mig-rep-011).
    soft_deleted INTEGER NOT NULL DEFAULT 0 CHECK (soft_deleted >= 0),
    -- Documents this run wrote: inserted + updated + promoted twins.
    written      INTEGER NOT NULL DEFAULT 0 CHECK (written >= 0),
    CHECK (read = inserted + updated + unchanged + skipped + conflicts),
    PRIMARY KEY (run_id, collection)
) STRICT, WITHOUT ROWID;

-- mig-id-010: one row per document migration wrote, keyed by the `_id` lookup key (hex case folded, as
-- `ns_id_match`). No foreign key to the seven core tables: a row whose document a client later deletes stays and
-- makes the next source change a conflict (mig-id-015).
CREATE TABLE ns_import_documents (
    collection       TEXT    NOT NULL CHECK (collection IN ('entries', 'treatments', 'devicestatus', 'profile',
                                 'food', 'activity', 'settings')),
    id_key           TEXT    NOT NULL CHECK (id_key <> '' AND length(id_key) <= 1024),
    ns_id            TEXT    NOT NULL CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    -- 0 ObjectId, 1 string, 2 not known (read over the API, mig-api-034).
    id_kind          INTEGER NOT NULL CHECK (id_kind IN (0, 1, 2)),
    -- The other form of this id the source also held (mig-id-002), and its fingerprint when it was skipped.
    twin_ns_id       TEXT    CHECK (twin_ns_id <> '' AND length(twin_ns_id) <= 1024),
    twin_id_kind     INTEGER CHECK (twin_id_kind IN (0, 1, 2)),
    twin_fingerprint BLOB    CHECK (length(twin_fingerprint) = 32),
    -- Settings only: the stored identifier (mig-id-006).
    identifier       TEXT    CHECK (length(identifier) <= 1024),
    core_id          BLOB    NOT NULL CHECK (length(core_id) = 16),
    -- SHA-256 of the document as read, without `_id`.
    fingerprint      BLOB    NOT NULL CHECK (length(fingerprint) = 32),
    -- Source srvModified when numeric.
    source_modified  INTEGER,
    -- modified_at migration wrote (NULL when NULL).
    written_modified INTEGER,
    -- The run that last wrote this row.
    written_run      INTEGER NOT NULL,
    CHECK ((twin_ns_id IS NULL) = (twin_id_kind IS NULL) AND (twin_ns_id IS NULL) = (twin_fingerprint IS NULL)),
    PRIMARY KEY (collection, id_key)
) STRICT, WITHOUT ROWID;

-- mig-rep-012 / mig-rep-013 details, never a value. `kind` 'field': the document was imported, one field dropped
-- or substituted.
CREATE TABLE ns_import_skips (
    run_id     INTEGER NOT NULL REFERENCES ns_import_runs(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    collection TEXT    NOT NULL CHECK (collection IN ('entries', 'treatments', 'devicestatus', 'profile',
                           'food', 'activity', 'settings')),
    kind       TEXT    NOT NULL CHECK (kind IN ('skip', 'conflict', 'field')),
    reason     TEXT    NOT NULL CHECK (reason IN ('duplicate_id', 'unsupported_id', 'missing_id',
                           'unsupported_value', 'too_large_or_deep', 'not_json', 'not_object',
                           'not_written_by_migration', 'changed_in_t1scout', 'uncastable_field', 'missing_field',
                           'over_cap', 'not_numeric', 'out_of_range')),
    -- The document's `_id`, when it has a usable one.
    ns_id      TEXT    CHECK (ns_id <> '' AND length(ns_id) <= 1024),
    -- The source's position (line, index, ordinal).
    position   INTEGER NOT NULL CHECK (position >= 0),
    -- A fixed field name from the converter, and a fixed detail token (cast reason or BSON type name).
    field      TEXT    CHECK (length(field) <= 128),
    detail     TEXT    CHECK (length(detail) <= 64),
    PRIMARY KEY (run_id, seq)
) STRICT, WITHOUT ROWID;
