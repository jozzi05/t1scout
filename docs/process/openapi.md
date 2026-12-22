# OpenAPI document

t1scout generates an OpenAPI 3.1 document from the native HTTP handlers with
[utoipa](https://docs.rs/utoipa). The committed file is
[`docs/api/openapi.json`](../api/openapi.json).

## What the document covers

The document covers the t1scout-native API only. Today that is `GET /healthz`. As v3 and admin
routes land, they join the same document.

These stay out:

- Legacy Nightscout v1 and v2 routes (compatibility is specified in [`docs/api/`](../api/README.md)).
- The `/api` 404 catch-alls and the UI fallback.

There is no runtime endpoint that serves the document.

## Registering a native route

Every native route is registered on the OpenAPI router with `OpenApiRouter` and `routes!()`. A
handler is annotated with `#[utoipa::path]`, including a `description` on every response. The
handler's doc comment becomes the operation summary and description, so keep it free of internal
details.

Plain `Router::route` is only for routes that are deliberately excluded: the `/api` 404 catch-alls
and the UI fallback.

## Regenerating

After changing a native handler, its types, or the crate version, regenerate the document:

```bash
mise run openapi
```

That task sets `T1SCOUT_UPDATE_OPENAPI=1`, rewrites `docs/api/openapi.json`, and chains `mise run api:types`
to regenerate `web/src/api/schema.d.ts`. Do not set `T1SCOUT_UPDATE_OPENAPI` in CI.

`mise run test:server` fails when the committed OpenAPI document does not match the handlers. The failure
message is `run: mise run openapi`. `mise run lint:web` fails when `web/src/api/schema.d.ts` drifts from
`docs/api/openapi.json`. A workspace version bump changes `info.version` in the document, so it also requires
`mise run openapi`.
