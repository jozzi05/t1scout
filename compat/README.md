# API compatibility harness

Runs HTTP and Socket.IO cases against the pinned real Nightscout and against t1scout, and diffs the responses.
Every case implements one behaviour ID from the [API spec](../docs/api/README.md) (`v1-entries-001`, `auth-v1-012`, …).

```bash
mise run test:compat        # unit tests, then Nightscout vs. the recordings, then t1scout built from this tree, then the generated dataset load (CI job `compat`)
mise run test:compat:unit   # unit tests only (no Docker)
mise run compat:record      # re-record recorded/nightscout-15.0.9/ (review the git diff before committing)
mise run compat:dataset     # print the generated migration dataset (seed 202)
node compat/compat.mjs generate --seed 1 --readings 288   # print one day of synthetic data
node compat/compat.mjs dataset --seed 202                 # print the migration dataset
node compat/compat.mjs compare <left> <right>             # each side: base URL or a recordings directory
# compare --target t1scout <recordings-dir> <t1scout-url>  # left is the recordings directory, right the t1scout URL
compat/docker.sh check      # Nightscout vs. recordings, then t1scout vs. the same recordings
```

## Setup

Run `pnpm install --frozen-lockfile` at the repo root before calling the CLI or `docker.sh` directly.
The compat unit and recording tasks install first. The runner mounts only `compat/` (read-only, with
`compat/recorded` writable), the root `package.json` and `node_modules` (read-only), so `compat.mjs` resolves
`socket.io-client` offline without seeing the rest of the repo.

`compose.yaml` runs MongoDB and Nightscout **v15.0.9** (image pinned by digest; its source was checked
file by file against commit `c6a0d8e`, the commit the spec cites). `check` also builds the `t1scout` service
from the repository `Dockerfile` (tag `t1scout:compat`, `pull_policy: build`). All containers sit on an
`internal` network with no route outside and no published ports, so the harness CLI runs in a pinned `node`
container on that network (`docker.sh`). `record` and a Nightscout-only `compare` start MongoDB and Nightscout
only; they do not build or start t1scout.

The t1scout image is distroless, so it has no Compose healthcheck. `docker.sh check` polls
`GET http://t1scout:1337/healthz` from the runner (60 attempts, 1 s apart). On a timeout or any failed
`check`, it prints `compose logs t1scout` before tearing the stack down.

The API secret in `compose.yaml` is a placeholder for this throwaway local container only.
Requests authenticate with it as `api-secret: <sha1>` unless a case sets `"auth": false`.

The `t1scout` service gets the same placeholder as `API_SECRET` (stored on the first start, so it needs at
least 32 characters) and `T1SCOUT_LEGACY_FLAGS` listing every v1 flag with a handler plus `api-secret.header`.
Without both, every v1 route answers 404 (or ignores the runner's header), so v1 cases run against t1scout only
because of them. `test/compose.test.mjs` guards both settings. `api-secret.query` stays off: no case sends
`?secret=`.

SQLite for the t1scout container lives on tmpfs and is discarded with the stack.

`docker.sh` generates the three t1scout keys (`T1SCOUT_PEPPER`, `T1SCOUT_ENCRYPTION_KEY`, `T1SCOUT_JWT_KEY`)
from `/dev/urandom` per run and passes them through `${VAR:?}` in `compose.yaml`; nothing is committed, and
running `docker compose -f compat/compose.yaml` directly needs them set. `check` fails if any of them appears in
`compose logs t1scout`.

## Case format

One JSON file per case under `cases/<api>/<resource>/`, named after its `id`.

| Field | Meaning |
|---|---|
| `id` | Spec behaviour ID (`v<N>-<area>-<NNN>`, `auth-v<N>-<NNN>` or `rt-<area>-<NNN>`), optionally with a `-slug` when one behaviour needs several cases (`v1-entries-020-default-accept`). |
| `title`, `spec` | What is checked, and the spec file that defines the ID. |
| `setup` | Data inserted before the request (entries, treatments and devicestatus are emptied first). `generated: {seed, readings, collections}` uses the generator; `entries`/`treatments`/`devicestatus`/`activity`/`profile` arrays add literal documents. The generator never fills `activity` or `profile`. |
| `request` | `method`, `path` (with query string), optional `headers`, `body` (sent as JSON), `auth` (default `true`). |
| `expect.status` | Status the case must answer; a live run that gets another status fails. |
| `compareHeaders` | Response headers compared (default `["content-type"]`). |
| `normalise.ignoreKeys` | Body keys replaced by `<ignored>` wherever they appear (e.g. opaque error descriptions). |
| `unknowns` | `U-*` open questions from the spec this case settles or touches. |
| `socket` | Realtime cases only, see [Socket.IO cases](#socketio-cases). |
| `auth` | A throwaway v2 subject for the case's credential, see [Auth bootstrap](#auth-bootstrap). |
| `t1scout` | Optional. Ignored when comparing Nightscout with the recordings. See below. |

The full expectation is the recorded response in `recorded/nightscout-15.0.9/<id>.json`: status, compared
headers and body. Before recording or comparing, responses are normalised:

- `_id`s the case did not send become `<id:1>`, `<id:2>`, … in order of appearance (ids from setup data are kept);
- `srvModified` / `srvCreated` / `lastModified` become `<server-time>`;
- JSON bodies are compared structurally (key order does not matter), text bodies line by line.

Each case empties the collections it uses first, so the runner only accepts loopback or Docker service names
(no dots). Reset and setup use the public v1 `DELETE` and `POST` routes, the same as Nightscout. Entries,
treatments and device status are reset only when the case seeds them or its `request.path` starts with
`/api/v1/<collection>` or `/api/v3/<collection>` (`touchedCollections`), so a case never needs a DELETE route of
a collection it does not use; a CORS probe resets nothing. Cases that touch
activity (`setup.activity` present, or `request.path` starts with `/api/v1/activity`) then empty that
collection with one `GET /api/v1/activity.json?find[created_at][$gte]=1970-01-01T00:00:00.000Z&count=100000`,
`DELETE /api/v1/activity/<_id>` for each returned 24-hex `_id`, and a verify GET that must answer `[]`.
The other collections use a filtered DELETE per collection. Activity cases store `created_at` as an ISO string,
or omit it so Nightscout stamps now. A numeric or otherwise non-string `created_at` is not used.
A case stays `pending` until those writes succeed. Against t1scout, an activity case that throws in
activity reset or seed is `pend` while the case is `t1scout.pending`.
Profiles have no filtered DELETE either. A case touches profile when it sets `setup.profile` or its
`request.path` starts with `/api/v1/profile` or `/api/v1/profiles` (not `/api/v3/profile`). The runner then lists
`GET /api/v1/profile.json?count=1000`, sends `DELETE /api/v1/profile/<_id>` for each returned 24-hex `_id`, checks
that the list is `[]`, and posts `setup.profile` as one array to `POST /api/v1/profile`. `/profile` hides
soft-deleted profiles (`isValid: false`), so no case seeds one: the reset could not remove it.
The `v1-profile-*` cases are `t1scout.pending` while t1scout does not serve the delete route the reset needs.
`v1-profile-001-count-one` already matches: it runs first, so the reset finds no profile to delete.

Generated data starts at `2026-01-15T00:00:00Z`, so cases set explicit date bounds: Nightscout only looks at the
last 4 days otherwise (`v1-query-060`). Only generated data may be recorded; never point the recorder at a real site.

### Socket.IO cases

Use `rt-<area>-<NNN>[-slug]` from [the realtime spec](../docs/api/realtime.md), where the area is
`proto`, `legacy`, `delta`, `storage` or `alarm`. The harness uses `socket.io-client` **4.8.3** to match
Nightscout 15.0.9 (`rt-proto-001`). It connects at `/socket.io/` using polling only, without reconnection.
This avoids relying on native WebSocket addons across the host and Alpine runner.

Example case fields for a synthetic server:

```json
{
  "socket": {
    "namespace": "/storage",
    "timeoutMs": 5000,
    "subscribe": { "event": "subscribe", "payload": { "collections": ["entries"] } }
  },
  "request": { "method": "POST", "path": "/api/v3/entries", "body": { "sgv": 123 } },
  "expect": { "status": 201, "events": [{ "name": "create" }] }
}
```

- `socket.namespace` is required: `/`, `/storage` or `/alarm`. `timeoutMs` defaults to 5000 per wait.
- After reset and setup the runner starts listening, connects, then emits the optional `subscribe.event`
  with its `payload` object and waits for the acknowledgement before making the request.
- Omit `request` and `expect.status` together for a socket-only case. `expect.events` lists event names
  in arrival order (default `[]`). The runner returns as soon as the count is reached after the act.
  Wrong names and already buffered extras fail; an empty list does not test silence over time.

Recordings add `ack` and `events` to `{status, headers, body}`. Without a request the HTTP fields are
`null`, `{}` and `null`; without a subscription `ack` is `null`. Each event is `{name, payload}`.
The body, ack and payloads share one ID map, timestamp rules and `normalise.ignoreKeys`.
Keep credentials out of case files. The harness rejects credential-bearing responses before writing or
diffing them.

#### Auth bootstrap

The pinned Nightscout runs with `AUTH_DEFAULT_ROLES: denied`, and `/storage` accepts only an access token, API v3
only a JWT ([auth spec](../docs/api/auth.md)). A realtime or HTTP case asks for both with `auth`:

```json
"auth": { "subject": "compat-phone", "roles": ["admin"] },
"request": { "method": "POST", "path": "/api/v3/entries", "headers": { "Authorization": "Bearer ${jwt}" } }
```

After reset and setup the runner (`lib/auth.mjs`), using the API secret:

1. deletes any subject with that name, then `POST /api/v2/authorization/subjects` `{name, roles}`;
2. reads the derived `accessToken` from `GET /api/v2/authorization/subjects` (auth-v2-003);
3. exchanges it at `GET /api/v2/authorization/request/<token>` for a JWT (auth-jwt-001);
4. adds `accessToken` to the subscribe payload, replaces the literal `Bearer ${jwt}` header and a literal
   `${accessToken}` that is the whole `api-secret` header value or the whole `?token=` value, and sends the
   request without the harness's own `api-secret` (API v3 reads only `Authorization`, auth-v3-002; a v1 credential
   check must see only the case's credential);
5. deletes the subject again when the case ends, also when the bootstrap or the request failed.

An HTTP case with the token in the query:

```json
"auth": { "subject": "compat-verify", "roles": ["readable"] },
"request": { "method": "GET", "path": "/api/v1/verifyauth?token=${accessToken}" }
```

`auth.subject` is a lower-case name; `auth.roles` lists role names. `Bearer ${jwt}` and `${accessToken}` need
`auth`. `${accessToken}` may appear nowhere else (not in a path segment, another header or the body). A case with
`auth` sends no literal `api-secret` or `Authorization` value (`Bearer ${jwt}` aside); a case without `auth` may send
a literal `api-secret`, e.g. an obviously fake `wrong-secret` for a bad-credential case. The token and JWT live only in memory: errors name the step
and status (`auth: JWT request answered 401`), never a body or a URL, and a response containing either value
is refused like any other credential. Against t1scout, which has no v2 subjects yet, the first step fails and
a `pending` case reports `pend`.

`rt-storage-010` is the first recorded case: subscribe `/storage` to `entries`, `POST /api/v3/entries`, expect one
`create` whose `doc` has no `_id`.

### t1scout markers

Nightscout-vs-recordings ignores `t1scout`. `compare --target t1scout` applies it. With that flag the left
argument is the recordings directory and the right argument is the t1scout base URL. Pending cases still run
(including any socket steps). A pending connection error reports `pend`; a full match including ack and
events reports `STALE` and fails. Do not infer pending from a 404.

```json
"t1scout": { "pending": true }
```

```json
"t1scout": {
  "differs": {
    "reason": "Anonymous reads are refused; public read is opt-in.",
    "decision": "docs/adr/0003-auth-and-audit.md"
  }
}
```

| Marker | Meaning |
|---|---|
| `pending: true` | Endpoint or setup is not ready. An error or a difference reports `pend` and does not fail. A full match reports `STALE` and fails: remove the marker. A 5xx while pending is also `pend`. |
| `differs.reason` | Non-empty explanation of an intended whole-response difference. |
| `differs.decision` | Non-empty repo-relative `docs/` path (`docs/adr/…` or a spec under `docs/api/`). Host unit tests check that the file exists. |

`pending` and `differs` may both be set: the case is pending now and an intended difference once `pending` is
removed (`pending` decides the outcome while it is set). Unknown keys under `t1scout` are rejected.

With `--target t1scout`, a `differs` case may differ in status or body and reports `xdiff`. An error or a 5xx
still fails. A full match is `STALE` and fails. Unmarked cases fail on any difference or error.

## Generated migration dataset

`compat/lib/dataset.mjs` builds a seeded Nightscout storage dataset (`generateDataset({ seed: 202 })`) covering
every collection and the edge cases in [the migration spec](../docs/migration/README.md#edge-cases-the-generated-dataset-must-contain).
Nothing is committed: later import tests generate the same documents on the fly.

`mise run test:compat` loads that dataset after the API compare: Mongo is filled with `mongosh` (the script is
fed on stdin, never on the command line), Nightscout is restarted so it caches the stored roles and subjects,
then Mongo counts/`_id` types and HTTP reads are checked. `node compat/compat.mjs dataset-load` runs the HTTP
check on the compose network after that insert. Logs print collection names, counts and `_id`s only.
The loader refuses any Mongo target other than the compose service `mongo` and database `nightscout`.

## Reading a diff

```text
DIFF  v1-entries-001
        status: 200 ≠ 500
        body[0].direction: "Flat" ≠ (missing)
        body line 2: "\"2026-01-15T03:10:00.000Z\"…" ≠ …
3 passed, 1 failed, 4 cases
```

Left is the first argument (the recordings in `test:compat`), right the second. With `--target t1scout`, left is the recordings directory and right is the t1scout URL.

Against t1scout the same run also prints:

```text
pend  v1-entries-001
xdiff v1-entries-040
STALE v1-entries-051
```

`pend` and `xdiff` do not count as failed. `STALE` and unexpected diffs do.
