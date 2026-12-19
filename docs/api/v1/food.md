# API v1: food

The food database and quick picks used by the bolus wizard and care portal. Shared rules are in
[query.md](query.md); food reads take **no** `find`, `count` or `sort`.

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`). Router: `lib/api/food/index.js`
(below: `api/food`). Storage: `lib/server/food.js` (below: `server/food`).

## Endpoints

| Method | Path | Permission | Source |
|---|---|---|---|
| GET | `/api/v1/food` (`.json`) | `api:food:read` | `api/food:25-29` |
| GET | `/api/v1/food/quickpicks` | `api:food:read` | `api/food:31-35` |
| GET | `/api/v1/food/regular` | `api:food:read` | `api/food:37-41` |
| POST | `/api/v1/food` | `api:food:read` + `api:food:create` | `api/food:46-75` |
| PUT | `/api/v1/food` | `api:food:read` + `api:food:update` | `api/food:78-107` |
| DELETE | `/api/v1/food/{id}` | `api:food:read` + `api:food:delete` | `api/food:109-118` |

Auth details: [auth.md](../auth.md).

## Reads

| ID | Behaviour | Source |
|---|---|---|
| v1-food-001 | `GET /food` returns **all** non-deleted food documents of every `type`, no limit, in natural (storage) order. | `server/food:163-168` |
| v1-food-002 | `GET /food/quickpicks` returns `type: "quickpick"` records whose `hidden` is neither `true` nor `"true"`, sorted by numeric `position` (string or number; missing/unparsable last). | `server/food:170-189`, `lib/food/quickpick.js` (`byPosition`) |
| v1-food-003 | `GET /food/regular` returns `type: "food"` records, natural order. | `server/food:191-195` |
| v1-food-004 | Read errors are ignored: **200** with body `null`. | `api/food:26-28`, `lib/storage/run-with-callback.js` |
| v1-food-005 | `hidden`, `hideafteruse`, `position` may be stored as strings (`"false"`, `"3"`; the built-in editor form-encodes) or as booleans/numbers (JSON clients); reads return them as stored. | `lib/food/quickpick.js` (header comment), `server/food:170-189` |

## Writes

| ID | Behaviour | Source |
|---|---|---|
| v1-food-020 | POST and PUT take one object or an array (≤ 10 000); shape errors → 400 `Invalid food payload` / `Too many food records` ([v1-query-101](query.md#write-payloads)). | `api/food:47-56,79-88` |
| v1-food-021 | `_id`, if present and not null, must be 24-hex, else **400** `Invalid _id format`. | `api/food:59-63,91-95` |
| v1-food-022 | POST **always overwrites `created_at` with now**. A missing `_id` gets a new ObjectId; a 24-hex `_id` is upserted (replace) — so POST with an existing `_id` replaces that food. | `server/food:50-68` |
| v1-food-023 | PUT replaces by `_id` (upsert); a missing `_id` gets a new ObjectId (insert). `created_at` is kept if sent, else now. | `server/food:98-133` |
| v1-food-024 | Both answer **200** with a JSON **array** of the stored documents (even for a single-object body), each with `_id`, `created_at`, `srvModified`, `srvCreated`. | `server/food:81-96,146-161`, `api/food:65-74,97-106` |
| v1-food-025 | Database error → **500** `Mongo Error`. | `api/food:66-69,98-101` |
| v1-food-026 | `DELETE /food/{id}`: non-hex id → 400 `Invalid _id format`; otherwise deletes both id forms and always answers **`200 {}`**. | `api/food:109-118`, `server/food:197-204` |

## Examples (generated data)

```http
POST /api/v1/food HTTP/1.1
Content-Type: application/json

{"type":"food","category":"Synthetic","subcategory":"Test","name":"Test bread","portion":50,"unit":"g","carbs":24,"fat":2,"protein":4,"energy":520,"gi":2}
```

```json
[{"type":"food","category":"Synthetic","subcategory":"Test","name":"Test bread","portion":50,"unit":"g",
  "carbs":24,"fat":2,"protein":4,"energy":520,"gi":2,"created_at":"2026-01-15T08:00:00.000Z",
  "_id":"65a4f0000000000000000005","srvModified":1768464001000,"srvCreated":1768464001000}]
```

## Unknowns

- U-food-1: No client in the survey (pending) is known to use these endpoints; they may be out of t1scout scope.
