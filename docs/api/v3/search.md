# API v3: search (`GET /api/v3/{collection}`)

Filtering, sorting, paging and field selection. Shared rules (envelope, formats, auth, errors, date parsing) are
in [conventions.md](conventions.md).

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`); paths without `lib/` are relative to `lib/api3/`.
Below, `input.js` = `lib/api3/generic/search/input.js`, `operation.js` = `lib/api3/generic/search/operation.js`.

## Request

| ID | Behaviour | Source |
|---|---|---|
| v3-search-001 | Permission `api:{col}:read`; for `settings` `api:settings:admin`. | `operation.js:19-23` |
| v3-search-002 | Reserved query parameters: `token`, `sort`, `sort$desc`, `limit`, `skip`, `fields`, `now`. `token` and `now` have no effect at all. Every other parameter is a filter. | `input.js:110,118-133` |
| v3-search-003 | There is **no default time window** (unlike v1-query-060): without filters the search covers the whole collection, newest or oldest first depending on the sort, up to `limit`. | `operation.js:25-42` |

## Filters

| ID | Behaviour | Source |
|---|---|---|
| v3-search-010 | A filter parameter is `<field>$<operator>=<value>`; the last `$<letters>` suffix is the operator (regex `(.*)\$([a-zA-Z]+)`). Without suffix the operator is `eq`. | `input.js:9,135-150` |
| v3-search-011 | Operators: `eq` `ne` `gt` `gte` `lt` `lte` (MongoDB `$eq` … `$lte`), `in` and `nin` (value split on `\|`), `re` (`$regex`, value as a string, no options). Any other letters → **400** `Unsupported filter operator <op>`, e.g. a parameter named `$where` → `Unsupported filter operator where`. | `input.js:111,140-149`, `storage/mongoCollection/utils.js:42-81` |
| v3-search-012 | Field names are not checked: any name, including dotted paths (`carbs`, `boluscalc.carbs`), is used as given. | `input.js:136-153`, `storage/mongoCollection/utils.js:37-40` |
| v3-search-013 | All filters are combined with AND, plus `isValid ≠ false`. Several operators on one field combine on that field (`date$gte=…&date$lt=…`). | `storage/mongoCollection/utils.js:25-98`, `operation.js:32` |
| v3-search-014 | `filter_parameters=<expr>` packs several filters into one parameter: `<expr>` is split before every whitespace-preceded `field$op=` whose operator is known (e.g. `type$eq=sgv sgv$gte=100`); a text without such a start is one filter. The parameter may repeat. | `input.js:49-102,122-129` |

### Value coercion

Applied in this order to every filter value (`input.js:15-46`):

| ID | Behaviour | Source |
|---|---|---|
| v3-search-020 | A strictly numeric string becomes a number (`sgv$gte=100` → `100`). So `identifier=123` searches for the **number** 123. | `input.js:17`, `shared/stringTools.js:7-9` |
| v3-search-021 | `true` / `false` become booleans. | `input.js:20-24` |
| v3-search-022 | A value in single quotes loses the quotes and stays a string; as this happens after the number step, `'123'` searches for the string `"123"`. | `input.js:27-29` |
| v3-search-023 | For `date`, `srvModified`, `srvCreated`: the value is parsed as a date (v3-common-061) and becomes epoch ms, so ISO strings and Unix seconds work (`date$gt=2026-01-15T08:00:00Z` → `1768464000000`). An unparsable value is used as is. t1scout RFC 2822 parse follows KD-5 and KD-75. | `input.js:31-36` |
| v3-search-024 | For `created_at`: parsed the same way and turned into UTC ISO with milliseconds (`2026-01-15T10:00:00+02:00` → `2026-01-15T08:00:00.000Z`), then compared **as a string** with the stored `created_at`. | `input.js:38-43` |
| v3-search-025 | `in`/`nin` lists are split from the string form, so their elements are **strings** even when they look like numbers (`sgv$in=100\|120` matches only string values). | `storage/mongoCollection/utils.js:67-73` |

## Sorting

| ID | Behaviour | Source |
|---|---|---|
| v3-search-030 | `sort=<field>` ascending, `sort$desc=<field>` descending. Both given → **400** `Parameters sort and sort_desc cannot be combined`. | `input.js:163-180` |
| v3-search-031 | Tie-breakers are always appended in the same direction: `identifier`, `created_at`, `date`, `_id`. Without a sort parameter the order is `identifier, created_at, date, _id` **ascending**, not by time. | `input.js:182-193` |

## Paging

| ID | Behaviour | Source |
|---|---|---|
| v3-search-040 | `limit`: default and maximum `API3_MAX_LIMIT` (1000). The value must be digits only (surrounding spaces allowed) and 1…max; anything else (`0`, `1001`, `-1`, `1e2`, `0x10`) → **400** `Parameter limit out of tolerance`. An empty `limit=` means the default. | `generic/collection.js:76-99`, `const.json:6` |
| v3-search-041 | `skip`: default 0. Accepted when `!isNaN(value) && value >= 0` in JavaScript, then truncated with `parseInt(value, 10)`: `skip=2.7` → 2, `skip=0x10` → 0. Otherwise (`-1`, `abc`) → **400** `Parameter skip out of tolerance`. | `input.js:200-214` |
| v3-search-042 | When several parameters are invalid, the first in the order filter → sort → limit → skip decides the answer. | `operation.js:27-36` |

## Response

| ID | Behaviour | Source |
|---|---|---|
| v3-search-050 | **200** `{"status":200,"result":[…]}` (or CSV/XML, v3-common-021); no match → `"result":[]`. No `Last-Modified` or `ETag`. | `operation.js:36-50`, `shared/renderer.js:117-122` |
| v3-search-051 | Each document has `identifier` (v3-common-050), back-filled `srvModified`/`srvCreated` (v3-common-054), and no `_id`. | `operation.js:46`, `storage/mongoCollection/find.js:86-99` |
| v3-search-052 | `fields`: absent or `_all` → whole documents. `fields=a,b,c` → only those keys, split on `,` without trimming; a dotted entry keeps only that sub-path (`fields=profile.units`). System fields are **not** kept unless listed (no `identifier` unless asked for). | `shared/fieldsProjector.js:10-40,53-62,100-112`, `operation.js:47` |

## Examples (generated data)

AAPS first load of glucose (A3 in the client survey):

```http
GET /api/v3/entries?sort=date&date$gt=1768463700000&limit=500 HTTP/1.1
Authorization: Bearer <jwt>
```

```json
{"status":200,"result":[
  {"type":"sgv","sgv":123,"direction":"Flat","device":"synthetic-cgm","date":1768464000000,"utcOffset":0,
   "app":"synthetic-uploader","created_at":"2026-01-15T08:00:00.000Z",
   "identifier":"6b840500-97d0-5933-b68e-2d5eb0d244c3","srvModified":1768464001000,"srvCreated":1768464001000}]}
```

Newest profile (A9), only two fields:

```http
GET /api/v3/profile?sort$desc=date&limit=1&fields=defaultProfile,date
```

```json
{"status":200,"result":[{"defaultProfile":"Synthetic","date":1768464000000}]}
```

Errors:

```http
GET /api/v3/entries?limit=0
```

```json
{"status":400,"message":"Parameter limit out of tolerance"}
```

```http
GET /api/v3/entries?sgv$like=1
```

```json
{"status":400,"message":"Unsupported filter operator like"}
```

## Known differences (t1scout)

Nightscout behaviour stays in the tables above. t1scout differs as follows.

- **v3-search-024 KD** — `created_at` is compared as an instant, not as an ISO string.
- Ties on the sort key, and the order when `sort` is absent, use the core row `id` (insertion order). Nightscout appends `identifier`, `created_at`, `date`, `_id` (v3-search-031).
- Filter and sort values are cast to the column type. A text `identifier=123` searches for the string `"123"`. Nightscout turns a numeric-looking string into a number first (v3-search-020).
- `0x10` and `1e400` on a numeric filter value answer 400. Nightscout's `parseFloat` accepts them.
- A quoted numeric value (`sgv='100'`) answers 400. Nightscout keeps a quoted value as a string.
- `in` / `nin` / `re` keep numeric-looking text as written on text columns. Nightscout coerces `1e2` to `100` before the split. On a numeric column, `sgv$in=100|120` matches numbers; Nightscout matches only string values (v3-search-025).
- An identical repeated query key answers 400 `duplicate query parameter`. Duplicate `limit` / `skip` keep Nightscout's out-of-tolerance messages. `filter_parameters` may still repeat.
- More than 1000 query parameters answers 400. Nightscout's `qs` drops the rest.
- Bracket keys (`sgv[$gte]=1`) are literal names and fail the allow-list.
- An unknown sort or filter field answers 400 `unknown or unsupported field`. Nightscout sorts or filters on the name as given (v3-search-012).
- `fields` accepts at most 100 names; more answers 400 `too many fields`.
- A `+` offset that arrived as a space on a v3 date operand is repaired before parsing, matching v1-query-063.
- A user `isValid` filter is ignored; search always hides `isValid = false`.
- An invalid `re` answers 400 (KD-22). Nightscout is expected to answer 500 `Database error` (U-search-2, still open).
- `re` on a non-text column answers 400 (KD-23).
- An unparsable non-numeric Instant operand (`date$gt=nope`) answers 400. Nightscout keeps the string. A numeric Instant fallback (`date$gt=0`) is accepted as epoch milliseconds.
- `skip=Infinity`, `skip=.5` and a whitespace-only `skip` answer 400. Nightscout can pass `NaN` on.

## Unknowns

- U-search-1: A repeated filter parameter (`type=sgv&type=mbg`) reaches `parseValue` as an array (express `qs`
  parsing); the resulting MongoDB `$eq` on an array was not traced. Settle by case.
- U-search-2: An invalid regular expression in `re` (`notes$re=(`) is expected to fail in MongoDB → 500
  `Database error` (v3-common-031). Confirm by case.
- U-search-3: Key order of the returned documents (MongoDB storage order plus the appended `identifier`,
  `srvModified`, `srvCreated`); clients are not known to depend on it.
