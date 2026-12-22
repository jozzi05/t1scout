# API compatibility harness

Runs the same HTTP requests against the pinned real Nightscout and against t1scout, and diffs the responses.
Every case implements one behaviour ID from the [API spec](../docs/api/README.md) (`v1-entries-001`, …).

```bash
mise run test:compat        # unit tests, then all cases against Nightscout in Docker vs. the recordings, then the generated dataset load (CI job `compat`)
mise run test:compat:unit   # unit tests only (no Docker)
mise run compat:record      # re-record recorded/nightscout-15.0.9/ (review the git diff before committing)
mise run compat:dataset     # print the generated migration dataset (seed 202)
node compat/compat.mjs generate --seed 1 --readings 288   # print one day of synthetic data
node compat/compat.mjs dataset --seed 202                 # print the migration dataset
node compat/compat.mjs compare <left> <right>             # each side: base URL or a recordings directory
```

## Setup

`compose.yaml` runs MongoDB and Nightscout **v15.0.9** (image pinned by digest; its source was checked
file by file against commit `c6a0d8e`, the commit the spec cites). All containers sit on an `internal` network
with no route outside and no published ports, so the harness CLI runs in a pinned `node` container on that network
(`docker.sh`). A t1scout container will join the same network to be compared live.

The API secret in `compose.yaml` is a placeholder for this throwaway local container only.
Requests authenticate with it as `api-secret: <sha1>` unless a case sets `"auth": false`.

## Case format

One JSON file per case under `cases/<api>/<resource>/`, named after its `id`.

| Field | Meaning |
|---|---|
| `id` | Spec behaviour ID, optionally with a `-slug` when one behaviour needs several cases (`v1-entries-020-default-accept`). |
| `title`, `spec` | What is checked, and the spec file that defines the ID. |
| `setup` | Data inserted before the request (all collections are emptied first). `generated: {seed, readings, collections}` uses the generator; `entries`/`treatments`/`devicestatus` arrays add literal documents. |
| `request` | `method`, `path` (with query string), optional `headers`, `body` (sent as JSON), `auth` (default `true`). |
| `expect.status` | Status the case must answer; a live run that gets another status fails. |
| `compareHeaders` | Response headers compared (default `["content-type"]`). |
| `normalise.ignoreKeys` | Body keys replaced by `<ignored>` wherever they appear (e.g. opaque error descriptions). |
| `unknowns` | `U-*` open questions from the spec this case settles or touches. |

The full expectation is the recorded response in `recorded/nightscout-15.0.9/<id>.json`: status, compared
headers and body. Before recording or comparing, responses are normalised:

- `_id`s the case did not send become `<id:1>`, `<id:2>`, … in order of appearance (ids from setup data are kept);
- `srvModified` / `srvCreated` become `<server-time>`;
- JSON bodies are compared structurally (key order does not matter), text bodies line by line.

Each case empties the target first, so the runner only accepts loopback or Docker service names (no dots).

Generated data starts at `2026-01-15T00:00:00Z`, so cases set explicit date bounds: Nightscout only looks at the
last 4 days otherwise (`v1-query-060`). Only generated data may be recorded; never point the recorder at a real site.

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

Left is the first argument (the recordings in `test:compat`), right the second.
