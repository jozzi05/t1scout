# Migration specification

How an existing Nightscout site moves to t1scout (milestone M6, [roadmap](../roadmap.md)): what is read, from
where, how each document arrives, what happens on a re-run, how t1scout keeps up with the old site until cutover,
what becomes of roles, tokens, the API secret and settings, and what the owner is told afterwards. It is written
before any import code, so the implementation issues (#202–#214) can cite it.

The upstream reference is the one the API specs use: `nightscout/cgm-remote-monitor` **v15.0.9**, commit
`c6a0d8ed65637bc90d3090e6e7a0f752041c57fd` (see [the API README](../api/README.md#pinned-reference)). Every
citation is `path:line` at that commit, or a behaviour ID of the API specs, which carry their own citations.

| File | Covers |
|---|---|
| [sources.md](sources.md) | The three sources (Nightscout API, JSON export, MongoDB URL): what each reads, how, and how exactly |
| [documents.md](documents.md) | Field mapping per collection, what is cast and what is kept verbatim (`_id`, `identifier`, `srvModified`), identity, idempotency and re-runs |
| [access.md](access.md) | Roles, subjects and tokens (ADR 0005 §8), the API secret and access tokens (auth spec D1–D3), site settings |
| [sync.md](sync.md) | Continuous sync from the old site, and cutover |
| [report.md](report.md) | The migration report and the audit entries of a run |

## Principles

These hold everywhere in this spec; behaviours below refine them.

1. **The source is never written to.** Migration only reads from the old site, its database or its files. Every
   change to the old site (turning it off, revoking its secret) is the owner's, done outside t1scout.
2. **Documents arrive as Nightscout stored them.** Unknown fields are kept and known fields are cast to their
   type ([ADR 0006](../adr/0006-storage-schema.md)), so a client reading t1scout sees what it saw on the old site,
   with only the spelling of dates and numbers normalised. A value that can't be cast skips its document, with a
   reason in the report. Where a source can't show the stored form, the report says what was lost (fidelity
   levels below).
3. **Nothing is lost silently.** Every document read ends up in exactly one report count (inserted, updated,
   unchanged, skipped), and every skip has a reason.
4. **A run can be repeated.** Running the same import again changes nothing; running it after the source changed
   applies only the changes.
5. **Health data and credentials stay private.** The report, logs and audit entries never contain document values,
   the API secret, tokens, or the MongoDB URL.
6. **Access is never wider after migration than before** (ADR 0003 amendment: legacy surfaces may be weaker than
   t1scout's standard, but never weaker than Nightscout). Where migration has to choose, it narrows and tells the
   owner.

## Run lifecycle

An **import run** is one pass over one source: check the credential, read every collection, write, report. The
owner starts it in the migration wizard (#212). **Continuous sync** ([sync.md](sync.md)) is a series of small
runs after the first one, until **cutover**.

| ID | Behaviour | Why / source |
|---|---|---|
| mig-run-001 | Starting a run needs the permission `import:run` (ADR 0005 §1). Writing the migrated roles and tokens is also subject to the no-escalation rule (ADR 0005 §2), so in practice the Owner runs it. | ADR 0005 §1–2 |
| mig-run-002 | Steps, in order: (1) check the source and credential ([mig-src-001](sources.md#common-to-every-source)); (2) read the site settings and default roles; (3) a **preview**: counts per collection and the planned roles, tokens and settings, with nothing written; (4) after the owner confirms, write the data collections; (5) write roles, then tokens, then settings; (6) the report and the audit entry. | Owner sees what will happen before anything is written. |
| mig-run-003 | Only one run (import or sync round) at a time per t1scout instance; starting a second one while one is running is refused with a clear message. | Idempotency rules assume a single writer. |
| mig-run-004 | A run that stops (crash, restart, network loss, the owner cancels) can be **resumed**: it continues per collection from its last checkpoint. Because writes are idempotent ([mig-id-013](documents.md#idempotency-and-re-runs)), resuming from an earlier point than necessary is harmless. Only the newest run can be resumed, and only when it was cancelled or failed and reads the same source (kind, fidelity, site units and the same server, database or file); otherwise the resume is refused rather than started afresh. A resumed run is a second run record with its own report and audit entry; it carries the checkpoints and finished collections over, not the counts. A run left `running` by a crash is ended as failed (interrupted) at the next start. | #203 (resumability) |
| mig-run-005 | Roles and tokens are written in one transaction: a token never exists without the roles it was migrated with. | ADR 0005 §8 |
| mig-run-006 | The run reads the source one page at a time with one request or cursor in flight, so the old site keeps serving its clients during the import. | #204 (rate limited) |

## Fidelity levels

What a source can show limits what migration can keep. Each run records its level in the report
([mig-rep-010](report.md#contents)).

| Level | Sources | Meaning |
|---|---|---|
| **Exact** | MongoDB URL; Extended JSON export ([mig-export-001](sources.md#json-export)); Nightscout API with an admin access token ([mig-api-020](sources.md#nightscout-api)) | Every document as stored, including `_id`, soft-deleted documents and the v3 `settings` collection. Over the API, whether a lower-case 24-hex `_id` is an ObjectId or a string stays unknown, which no client can observe ([mig-api-034](sources.md#what-the-api-cannot-show)). |
| **API** | Nightscout API with the API secret only; v1 JSON files ([mig-export-002](sources.md#json-export)) | What API v1 shows: the losses in [mig-api-030…035](sources.md#what-the-api-cannot-show). The report lists each loss with the number of documents it affects. |

The M6 done criterion, "import of a generated Nightscout dataset round-trips exactly", is tested at the **Exact**
level (#211).

## Behaviour IDs

IDs are `mig-<area>-<NNN>`, stable and never renumbered (retire an ID by marking it removed), with gaps so related
behaviours can be added in place, as in the API specs. Areas:

| Area | File | Area | File |
|---|---|---|---|
| `run` | this file | `role`, `token` | [access.md](access.md) |
| `src`, `api`, `export`, `mongo` | [sources.md](sources.md) | `cred`, `set` | [access.md](access.md) |
| `doc`, `id` | [documents.md](documents.md) | `sync`, `cut` | [sync.md](sync.md) |
| | | `rep` | [report.md](report.md) |

Tests cite the ID they prove, the way the compatibility harness cites `v1-…` and `v3-…` IDs. Open questions are
`U-mig-<n>` in each file's **Unknowns**; maintainer decisions are listed below.

## Edge cases the generated dataset must contain

The generated dataset (#202) is what the import tests run against. It must contain at least the following, each
with generated values only:

- per collection: documents with and without `identifier`, with and without `srvModified`/`srvCreated`, and
  soft-deleted ones (`isValid: false`) ([mig-doc-001…004](documents.md#every-collection));
- `_id` as ObjectId, as a lower-case 24-hex string, as an upper-case 24-hex string, as a non-hex string, and the
  same id stored in both forms ([mig-id-001…005](documents.md#identity));
- unknown fields, nested objects, arrays, `null` values, strings with HTML markup;
- entries with a string `date`, treatments with string `carbs`/`insulin` and without them, a treatment with
  `glucose` and `units: "mmol"`, a profile in mmol/L, food with string `hidden`/`position`;
- `activity` documents (no server dates); `settings` documents as AAPS writes them;
- stored roles (including one named like a built-in, one named `aaps-client`, one named `legacy-<x>`, one with a
  string that grants nothing), subjects referring to built-in, stored and missing roles, default roles other
  than `readable`;
- a subject document still carrying stored `accessToken`/`digest` fields ([mig-token-004](access.md#subjects-and-tokens)).

## Decisions for the maintainer

Proposed defaults are written into the behaviours; each needs a yes or a change before the issue that implements it
starts.

1. **`srvModified` after the first run** ([mig-id-012](documents.md#idempotency-and-re-runs)): the first run keeps
   it verbatim; re-runs and sync stamp a fresh one from t1scout's clock, so a v3 history client already reading
   t1scout never misses a change. The alternative (always verbatim) can hide documents from AAPS.
2. **Hard deletes on the source** ([mig-sync-020](sync.md#deletions)): mirrored as soft deletes in t1scout, only for
   documents migration wrote and nobody changed in t1scout since.
3. **Units in treatments and profiles** ([mig-doc-030](documents.md#per-collection-notes)), decided on #125: backlog
   decision 2 (#122, glucose in mg/dL only) applies to entries and t1scout's own fields. Treatment and profile
   values are stored in their own unit and converted where t1scout reads them (ADR 0006 §5). A value without
   `units` is pinned on import to the source site's display units, or to the owner's choice on the migration
   screen when the source doesn't reveal them.
4. **The API source without an admin token** ([mig-api-020](sources.md#nightscout-api)): allowed, at the
   **API** level with the losses listed. The alternative is to refuse and require an admin access token.
5. **Continuous sync over the API only** ([mig-sync-001](sync.md#continuous-sync)): the MongoDB URL is never
   stored, so sync needs the API. The alternative stores the URL encrypted until cutover.
6. **Role name collisions** ([mig-role-006](access.md#roles)) and **a non-empty t1scout** ([mig-id-015](documents.md#idempotency-and-re-runs)):
   migration stops before writing access data on a role name conflict, and never overwrites a document it did
   not write.

## Open questions

All `U-mig-*` questions, collected from the files:

| ID | Question | File |
|---|---|---|
| U-mig-1 | How to reach, over API v1, documents the date window hides (entries with a string `date`, treatments without `created_at`) | [sources.md](sources.md#unknowns) |
| U-mig-2 | How the pinned container's API v1 serialises BSON types other than ObjectId, string, number, boolean, array, object (dates, `Long`, `Decimal128`, binary) | [sources.md](sources.md#unknowns) |
| U-mig-3 | Whether to accept `mongodump` BSON archives and compressed files | [sources.md](sources.md#unknowns) |
| U-mig-4 | Whether a v1 JSON array of devicestatus or treatments can be told apart from a mongoexport `--jsonArray` file in relaxed mode | [sources.md](sources.md#unknowns) |
| U-mig-5 | Minimum MongoDB server version to support, and whether Atlas shared tiers need anything special | [sources.md](sources.md#unknowns) |
| U-mig-6 | How ADR 0006 stores the ObjectId/string distinction of `_id`, and whether it allows non-string `_id`s (answered) | [documents.md](documents.md#unknowns) |
| U-mig-7 | Two documents with the same `identifier` in one collection: does ADR 0006 allow it? (answered: yes) | [documents.md](documents.md#unknowns) |
| U-mig-8 | Whether any client keys on `srvCreated` such that a missing value must be kept missing (no back-fill on import) | [documents.md](documents.md#unknowns) |
| U-mig-9 | Verifying an API secret given with a MongoDB or file source when the old site is not reachable | [access.md](access.md#unknowns) |
| U-mig-10 | A subject role name that matches no role anywhere: keep it translated (`legacy-<name>`) or as given | [access.md](access.md#unknowns) |
| U-mig-11 | Which other site settings (language, time format, alarm thresholds and snoozes, title) the wizard should offer | [access.md](access.md#unknowns) |
| U-mig-12 | The default sync interval and the window for detecting hard deletes | [sync.md](sync.md#unknowns) |
| U-mig-13 | How a sync round sees changes to `food` and `activity`, which have no usable change cursor | [sync.md](sync.md#unknowns) |
| U-mig-14 | How long a report is kept, and whether it is deleted with the audit entry it belongs to | [report.md](report.md#unknowns) |
