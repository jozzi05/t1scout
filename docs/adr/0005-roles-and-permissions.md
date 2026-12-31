# ADR 0005: Roles and permissions

- Status: accepted
- Date: 2026-12-20

## Context

Nightscout authorizes with Shiro-style permission strings (`domain:resource:action`, `*` matching any one part, a
comma meaning "all of these") matched by `shiro-trie`, and adds its default roles (shipped default `readable` =
`*:*:read`) to every credential ([auth.md](../api/auth.md#roles-and-permissions), auth-role-001…003,
auth-perm-001…004, auth-token-007). What a token may do is therefore hard to read off a role, wildcards grant
more than their author usually means, and an unrelated setting widens every token at once.

[ADR 0003](0003-auth-and-audit.md) and its amendment already decided: scoped, revocable device tokens, people
signing in with passkeys or GitHub, **no default roles**, and migration adding the source site's default roles
to migrated subjects explicitly (auth spec D4). [ADR 0002](0002-api-compatibility-scope.md) (amendment
2026-12-20) puts the whole legacy surface (API v1, v2, `api-secret`, `/pebble`) behind flags that are off by
default. This ADR decides the permission model behind all of that: what a permission is, which roles exist as
templates, how Nightscout's strings are translated at the edge, and what the UI shows.

Inputs: the auth spec ([auth.md](../api/auth.md)), the API v1 specs ([v1/](../api/v1/)), and the client surveys
([clients/](../api/clients/README.md)). Client citations below link the survey file; source line numbers are in
those files.

## Decision

### 1. Permissions are explicit resource × action pairs

A permission is one `resource:action` pair from a fixed list compiled into the server. There are no wildcards,
no hierarchy and no implied permissions: holding `entries:create` says nothing about `entries:read`.

| Resource | Actions | What it covers |
|---|---|---|
| `entries` | read, create, update, delete | Glucose readings and calibrations |
| `treatments` | read, create, update, delete | Insulin, carbs, temp targets, notes, site changes, … |
| `devicestatus` | read, create, update, delete | Pump, loop and uploader status |
| `profile` | read, create, update, delete | Therapy settings (basal, ratios, targets) |
| `food` | read, create, update, delete | Food database |
| `activity` | read, create, update, delete | Nightscout's `activity` collection (legacy v1 only) |
| `app-settings` | read, list, create, update, delete | Documents apps store in the v3 `settings` collection (e.g. AAPS `aaps`, `aaps-state`). `read` = one document by its identifier; `list` = search, history and realtime over all of them. Not t1scout's own settings. |
| `status` | read | Site name, units and thresholds (v1 `status`) |
| `alarms` | ack | Acknowledge or snooze an alarm |
| `site-settings` | read, update | t1scout's own settings, including public read and the legacy feature flags |
| `tokens` | read, create, update, delete | Device tokens (Nightscout "subjects") and which roles they have |
| `roles` | read, create, update, delete | Roles and their permissions |
| `users` | read, create, update, delete | People who sign in, and their roles |
| `audit-log` | read | The audit log |
| `import` | run | Migration and import from a Nightscout site |

Not a permission: **receiving alarms** (the `/alarm` socket, alarm banners) needs `entries:read`,
`treatments:read` and `devicestatus:read`, the data alarms are computed from. **Reports** are not a resource: a
report shows data, so it needs read on the data it shows (see the Reports viewer template). Both avoid a
permission that would silently overlap data permissions.

Four resources are **t1scout-only**: `site-settings`, `users`, `audit-log` and `import`. No Nightscout string
grants them (see §4), so they can only be given in the t1scout UI. `tokens` and `roles` are not t1scout-only: the
Nightscout `admin:api:subjects` and `admin:api:roles` strings map to them (§4), so the API secret and migrated
`legacy-admin` tokens can still manage device tokens such as AAPS clients.

Implementation: `t1scout_core::auth::Permission` is this closed list, declared in the table order above
(within a resource: `read`, `list`, `create`, `update`, `delete`, `ack`; `import` uses `run`). The stored
form is the `resource:action` string (`Permission::as_str` / `from_stored`, exact match). A
`PermissionSet` is a `u64` bitset with one bit per permission.

### 2. Roles, subjects and the absence of defaults

- A **role** is a named set of permissions. Role names are unique.
- **Tokens and users get roles.** What a credential may do is exactly the union of its roles' permissions:
  **there are no default roles**, nothing is inherited, and a token or user with no roles can do nothing.
  Creating a token or user requires choosing its roles.
- **Templates** are presets for creating a role (§3). They are not roles themselves, are never assigned
  implicitly, and changing a template later doesn't change roles made from it.
- **Public read** (ADR 0003, opt-in) is a site setting that names one role for requests without a credential.
  It is off by default and the UI warns permanently while it's on. It isn't a default role: it never adds
  anything to a request that carries a credential.
- **No privilege escalation** (as in Kubernetes RBAC): a caller can only create or change roles, tokens or users
  with permissions it holds itself, and `GET /api/v2/authorization/subjects` only returns the `accessToken` of
  tokens whose permissions the caller holds (auth spec D3). The last user with every `users` and `roles`
  permission cannot remove them from themselves.
- Each role records its **origin**: created in t1scout, created by a client through the v2 API (with the token
  that created it), or created during migration. Each role assignment records how it was added: in t1scout, by
  a client, or **"added during migration"** (D4).
- Every change to a role, a role's permissions or an assignment records an audit entry (ADR 0003).

Implementation: assignment origin is stored as `t1scout`, `client` or `migration` (the same tokens as
role origin). Assignments in this schema are token-only; user assignments are a later table. The
migration that creates the tables inserts no roles.

### 3. Role templates

`R` read, `C` create, `U` update, `D` delete, `L` list. "Clients" are the surveyed clients each template is
meant for; the last column is what they need, with the survey as source.

| Template | Permissions | Clients | Why these permissions |
|---|---|---|---|
| **Owner** | every permission | the person running the site | |
| **CGM uploader** | `entries` RCUD, `treatments` RCUD, `devicestatus` RC, `profile` R, `status` R | xDrip+ (uploader), Juggluco, xDrip4iOS (uploader), GlucoDataHandler, nightscout-librelink-up | Entries upload (all); treatment upsert and delete ([xdrip.md](../api/clients/xdrip.md), [juggluco.md](../api/clients/juggluco.md), [xdrip4ios.md](../api/clients/xdrip4ios.md)); entry delete ([xdrip4ios.md](../api/clients/xdrip4ios.md)); devicestatus upload (xDrip+, xDrip4iOS); `profile` and `devicestatus` reads (xDrip4iOS); `entries` U because a v3 create may deduplicate into a replace (auth-v3-007; Juggluco and nightscout-librelink-up v3 mode); v1 writes also need read (`v1-query` auth note). |
| **Closed loop** | `entries`, `treatments`, `devicestatus`, `profile`, `food` RCUD; `app-settings` RLCUD; `activity` R; `status` R; `alarms` ack | AAPS (main phone), Loop, Trio; Gluroo relays a looping app's requests | AAPS needs all four rights on its six v3 collections and `app-settings` L for search and the `/storage` socket ([aaps.md](../api/clients/aaps.md#permissions-aaps-expects)), and acknowledges alarms on `/alarm`; Loop and Trio write entries, treatments, devicestatus and profile, delete treatments (Trio also entries) and read profile ([loop.md](../api/clients/loop.md), [trio.md](../api/clients/trio.md)). With every read it is presented to clients as `*:*:read` (§5). |
| **Follower** | `entries`, `treatments`, `devicestatus`, `profile` R; `status` R | Nightguard (read only), xDrip+ follower, xDrip4iOS follower, nsfitbit, Garmin CGM+ GB | Reads only ([nightguard.md](../api/clients/nightguard.md), [xdrip.md](../api/clients/xdrip.md), [xdrip4ios.md](../api/clients/xdrip4ios.md), [nsfitbit.md](../api/clients/nsfitbit.md)); `/api/v2/properties` needs `entries` R + `treatments` R. CGM+ GB recommends a `readable` token ([watch-closed-source.md](../api/clients/watch-closed-source.md)); its endpoints are unknown. |
| **Caregiver** | Follower + `treatments` C + `alarms` ack | Nightguard with care entries | Nightguard posts temp targets, carbs and site changes ([nightguard.md](../api/clients/nightguard.md)). |
| **Watch** | `entries` R, `status` R | GlucoDataHandler (display only), Glance, cgm-pebble, Garmin xDrip+/Nightscout face, NightWear, ZightScout, Home Assistant | Glucose and units only ([garmin-xdrip-watchface.md](../api/clients/garmin-xdrip-watchface.md), [nightwear.md](../api/clients/nightwear.md), [zightscout.md](../api/clients/zightscout.md), [home-assistant.md](../api/clients/home-assistant.md), [glance.md](../api/clients/glance.md), [pebble-watchfaces.md](../api/clients/pebble-watchfaces.md)). `/pebble` and `properties` extras that need more are left out (§6). ZightScout's write test then gets 401, which it shows as "read-only token (safe)". |
| **Reports viewer** | `entries`, `treatments`, `devicestatus`, `profile`, `activity` R; `status` R | Nightscout Reporter; t1scout's own reports | Reporter reads these five collections and `status.json` ([nightscout-reporter.md](../api/clients/nightscout-reporter.md)). |

Implementation: `t1scout_core::auth::Template` compiles these seven presets. Creating a role from a template
copies `Template::permissions()`; later template edits do not rewrite roles.

Not templates, because the client creates its own role: AAPS client phones get the `aaps-client` role AAPS makes
through the v2 API (§5). urchin sends no credential at all, so it only works with public read
([pebble-watchfaces.md](../api/clients/pebble-watchfaces.md)). xDrip+'s engineering-mode activity upload needs
`activity` C added by hand.

### 4. Translating Nightscout strings into permissions

Shiro strings exist only at the edge: the v2 authorization API, the few v1/v2 endpoints that echo or test them,
and migration. They are translated when they arrive and are **never stored**: roles hold explicit permissions
only, every check is a lookup of one explicit permission, and any string t1scout returns is generated from the
explicit permissions (§5). Shiro matching is a stateless function at the edge, not part of the data model.

**Each permission has one Nightscout string**, the string pinned Nightscout checks for the same operation:
`<resource>:<action>` ↔ `api:<collection>:<action>` for the data resources (`app-settings` ↔ `api:settings:*`,
with `list` ↔ `api:settings:admin`), `status:read` ↔ `api:status:read`, `alarms:ack` ↔ `notifications:*:ack`,
`tokens:<a>` ↔ `admin:api:subjects:<a>`, `roles:<a>` ↔ `admin:api:roles:<a>` (with `read` ↔ `list`). The
t1scout-only resources have none.

**Rule (grants).** A granted string `G` gives permission `P` exactly when `shiro-trie` with the single grant `G`
permits `P`'s Nightscout string (auth-perm-001…003: `*` matches any one part, a granted prefix covers everything
below it, a comma in `G` grants each expansion). This reproduces Nightscout's decision for every operation
t1scout implements, and nothing more: a Shiro string can never grant a t1scout-only permission, not even `*`.

The grants the surveyed clients and Nightscout's built-in roles use:

| Granted string | Where it comes from | Explicit permissions |
|---|---|---|
| `*` | `admin` role; the API secret (auth-secret-009) | every permission except the t1scout-only ones |
| `*:*:read` | `readable` role (Nightscout's default); AAPS `aaps-client`; CGM+ GB | `entries`, `treatments`, `devicestatus`, `profile`, `food`, `activity`, `app-settings`, `status` read |
| `api:settings:admin` | `aaps-client` | `app-settings:list` |
| `api:settings:create`, `api:settings:update` | `aaps-client` | `app-settings:create`, `app-settings:update` |
| `notifications:*:ack` | `aaps-client` | `alarms:ack` |
| `api:status:read` | `status-only` role | `status:read` |
| `api:treatments:create` | `careportal` role | `treatments:create` |
| `api:devicestatus:create` | `devicestatus-upload` role | `devicestatus:create` |
| `api:activity:create` | `activity` role | `activity:create` |
| (none) | `denied` role | nothing |
| `api:entries` | written by hand | every `entries` action |
| `api:*:create` | written by hand | `create` on the seven data resources |

Built-in roles: auth-role-001; `aaps-client`: [aaps.md](../api/clients/aaps.md#authorization-admin-api-v2-master-phone-with-an-admin-token-only).

A granted string that gives nothing (e.g. `api:pebble:read` alone, `notifications:loop:push`,
`admin:api:permissions:read`, `*:*:write`, a typo) grants nothing and is dropped. The audit entry for the
role change records it, and migration lists it in its report (§8).

**Rule (checks).** Endpoints check explicit permissions. The table below is the contract for every Nightscout
check that a surveyed client's requests reach: "back" is the string t1scout writes for that permission (§5).

| Nightscout checks | Endpoint | Used by | t1scout requires | Back |
|---|---|---|---|---|
| `api:entries:read` | v1 entries GETs; v3 entries search | xDrip+, Trio, Nightguard, xDrip4iOS, GlucoDataHandler, Reporter, nightscout-librelink-up, Home Assistant, nsfitbit, urchin, NightWear, Garmin face, ZightScout; AAPS, Nightguard, nightscout-librelink-up (v3) | `entries:read` | `api:entries:read` |
| `api:entries:read` + `:create` | v1 `POST entries`; v3 `POST entries` checks `:create` or `:update` (auth-v3-007) | xDrip+, Juggluco, Loop, Trio, xDrip4iOS, GlucoDataHandler, Reporter, nightscout-librelink-up; AAPS, Juggluco, nightscout-librelink-up (v3) | v1: `entries:read` + `entries:create`; v3: `entries:create` (or `entries:update` for a replace) | `api:entries:read`, `api:entries:create` |
| `api:entries:update` | v3 `PATCH entries` | AAPS | `entries:update` | `api:entries:update` |
| `api:entries:read` + `:delete` | v1 `DELETE entries?find`; v3 `DELETE entries` | Trio, xDrip4iOS; AAPS | `entries:read` + `entries:delete` (v3: `entries:delete`) | `api:entries:delete` |
| `api:treatments:read` | v1 treatments GETs; v3 search | xDrip+, Trio, Nightguard, xDrip4iOS, Reporter, nsfitbit, urchin; AAPS, Nightguard (v3) | `treatments:read` | `api:treatments:read` |
| `api:treatments:read` + `:create` | v1 `POST treatments`; v3 `POST` | Loop, Trio, Nightguard, xDrip4iOS, ZightScout; AAPS, Juggluco, Nightguard (v3) | `treatments:create` (+ `treatments:read` on v1) | `api:treatments:create` |
| `api:treatments:read` + `:update` | v1 `PUT treatments`; v3 `PATCH` | xDrip+, Juggluco, Loop, xDrip4iOS; AAPS | `treatments:update` (+ read on v1) | `api:treatments:update` |
| `api:treatments:read` + `:delete` | v1 `DELETE treatments/{id}` and `?find`; v3 `DELETE` | xDrip+, Juggluco, Loop, Trio, xDrip4iOS; AAPS, Juggluco (v3) | `treatments:delete` (+ read on v1) | `api:treatments:delete` |
| `api:devicestatus:read` | v1 devicestatus GETs; v3 history | xDrip+, Nightguard, xDrip4iOS, Reporter, urchin; AAPS | `devicestatus:read` | `api:devicestatus:read` |
| `api:devicestatus:read` + `:create` | v1 `POST devicestatus`; v3 `POST` | xDrip+, Loop, Trio, xDrip4iOS; AAPS | `devicestatus:create` (+ read on v1) | `api:devicestatus:create` |
| `api:profile:read` | v1 `profile`, `profile.json`, `profile/current`; v3 search, history | Loop, Trio, Nightguard, xDrip4iOS, Reporter, nsfitbit, urchin; AAPS | `profile:read` | `api:profile:read` |
| `api:profile:read` + `:create` | v1 `POST profile`; v3 `POST` | Loop, Trio; AAPS | `profile:create` (+ read on v1) | `api:profile:create` |
| `api:food:read`, `api:food:create` | v3 `food` search, `POST` | AAPS | `food:read`, `food:create` | `api:food:read`, `api:food:create` |
| `api:settings:read`, `:create`, `:update`, `:delete` | v3 `settings` by id, `POST`, `PATCH`, `PUT` (upsert), `DELETE` | AAPS | `app-settings:read` / `:create` / `:update` / `:delete` | `api:settings:<action>` |
| `api:settings:admin` | v3 `settings` search and history; `/storage` socket for `settings` | AAPS | `app-settings:list` | `api:settings:admin` |
| `api:activity:read`, `api:activity:create` | v1 `activity.json`, `POST activity` | Reporter; xDrip+ (engineering mode) | `activity:read`, `activity:create` (+ read) | `api:activity:read`, `api:activity:create` |
| `api:status:read` | v1 `status` | xDrip+, Nightguard, Reporter, Home Assistant, NightWear, ZightScout | `status:read` | `api:status:read` |
| `api:pebble,entries:read` (both, auth-perm-002) | `GET /pebble` | GlucoDataHandler, Glance, urchin, cgm-pebble | `entries:read` (§6) | `api:entries:read` |
| `api:entries:read` + `api:treatments:read` | `GET /api/v2/properties` | Nightguard, Glance, nsfitbit | `entries:read` + `treatments:read` | both strings |
| `api:*:read` | `/alarm` socket admission | AAPS | `entries:read` + `treatments:read` + `devicestatus:read` (§1) | (contained in `*:*:read`) |
| `notifications:*:ack` | `/alarm` socket `ack` | AAPS | `alarms:ack` | `notifications:*:ack` |
| `authorization:debug:test` | `GET /api/v1/experiments/test` | Loop, xDrip4iOS | a valid credential, no permission (§6) | (none) |
| `admin:api:subjects:read`, `:create`, `:delete` | v2 `subjects` GET, POST, DELETE | AAPS (client control) | `tokens:read`, `:create`, `:delete` | `admin:api:subjects:<action>` |
| `admin:api:roles:list`, `:create`, `:update` | v2 `roles` GET, POST, PUT | AAPS (client control) | `roles:read`, `:create`, `:update` | `admin:api:roles:<action>` |
| caller-chosen string | `GET /api/v2/authorization/debug/check/{permission}` | AAPS (`api:settings:create`, `api:settings:update`) | the string is matched with `shiro-trie` against the caller's strings from §5 | — |

Sources: endpoints and strings from [auth.md](../api/auth.md#permission-strings-checked) and the v1 specs
(`docs/api/v1/*.md`, "Auth" columns); clients from the endpoint matrix in
[clients/README.md](../api/clients/README.md#endpoint-matrix) and the client files.

### 5. How the v2 authorization API presents roles

A permission set is written as Shiro strings by these steps, in order:

1. If the role holds every permission `*` gives, write `*`.
2. Else, if it holds every read `*:*:read` gives, write `*:*:read` and drop those reads.
3. Write each remaining permission's Nightscout string, in the order of the resource table (§1) and, within a
   resource, in the order read, list, create, update, delete, ack. t1scout-only permissions are not written.

This never writes a string that grants more than the role holds, and translating the output back (§4) gives the
same permissions. The output is the same for every role with the same permissions, whoever created it. Then:

- **Every role is presented by the steps above; no role keeps the strings it was given.** AAPS compares its
  role's `permissions` with its own list and rewrites the role whenever they differ (`ClientTokens.kt:198-208` in
  `nightscout/AndroidAPS` @ `9c8787b`). The list it writes for `aaps-client` (`*:*:read`, `api:settings:admin`,
  `api:settings:create`, `api:settings:update`, `notifications:*:ack`,
  [aaps.md](../api/clients/aaps.md#authorization-admin-api-v2-master-phone-with-an-admin-token-only)) is
  exactly what the steps generate from its permissions, in the same order, so AAPS sees no difference. A
  compatibility test pins this. If a later resource or a t1scout edit changes the output, AAPS writes its role
  again, as it intends.
- **`GET /roles`** lists every role with `{_id, name, permissions, notes}` as above. t1scout has no built-in
  roles, so none are added (AAPS ignores roles without `_id`, `ClientTokens.kt:198`).
- **`POST`/`PUT /roles`** translate the strings (§4) and store only the resulting permissions; the role's
  t1scout-only permissions are kept unchanged; the escalation rule (§2) applies to the result. The role keeps the
  name the client gave it (AAPS finds its role by the name `aaps-client`), and its origin is "created by a
  client".
- **`GET /subjects`** lists each token's role names as stored, including roles "added during migration", and
  `accessToken` as decided in D3 and limited by §2. A subject may name a role that doesn't exist; like Nightscout
  (auth-role-002) that name grants nothing but is kept. AAPS recognises its client tokens by `roles ==
  ["aaps-client"]` (`ClientTokens.kt:88`), so role lists must round-trip exactly.
- **`GET /request/{token}`** answers `permissionGroups` with one list per role, written as for `GET /roles`.
- **`GET /debug/check/{permission}`** and **`GET /api/v1/verifyauth`** match the checked string with
  `shiro-trie` against the caller's permissions written by the steps above. Nightscout's matching semantics,
  including "a checked `*` only matches a granted `*`" (auth-perm-003), therefore apply here and nowhere else.
- **`GET /api/v3/status`** reports `apiPermissions` per collection as the `crud` letters of the caller's data
  permissions (`settings` from `app-settings`).

### 6. Deliberate differences from Nightscout

- **No default roles** (ADR 0003, D4). Nightscout gives every token the default roles; t1scout doesn't.
- **`*` doesn't reach t1scout-only permissions.** The API secret and migrated `legacy-admin` roles can do everything
  Nightscout's admin could, but not manage people, site settings, the audit log or imports.
- **`/api/v1/experiments/test` needs only a valid credential.** Nightscout checks `authorization:debug:test`,
  which only `*` grants, so Loop and xDrip4iOS can only verify the API secret. The endpoint reveals nothing but
  "this credential is valid", and t1scout wants these apps on scoped tokens.
- **`/pebble` needs `entries:read`**, as the client survey recommends ([clients/README.md](../api/clients/README.md#recommendation-pebble-and-apiv2properties)), instead of
  `api:pebble:read` + `api:entries:read`. Its `iob` and `cob` fields are filled only with `treatments:read` and
  `devicestatus:read`, and `battery` only with `devicestatus:read`; clients treat them as optional.
- **Alarms need the reads they are computed from**, not all reads (§1).
- v1 keeps "a write also needs read" (`v1-query` auth note), so behaviour there is never looser than Nightscout's.
- **Comma checks across roles.** Nightscout builds one trie per role and `checkMultiple` ORs whole `check()`
  results, so a comma check whose expansions sit on two roles fails. t1scout presents the caller's union as one
  list, so that check passes. This affects `GET /api/v2/authorization/debug/check/{permission}` and the `*:*:`
  checks of `GET /api/v1/verifyauth` only; endpoint authorization uses explicit permissions.

### 7. What the UI shows

- **Roles** as a permission matrix: one row per resource, one checkbox per action, with a short description of
  each. No wildcard, "all" or "everything" option exists in the model or the UI; templates are the only
  shortcut, and creating a role from a template shows the ticked matrix before saving.
- Each role's **origin** ("created by AAPS using token *aaps-phone*", "created during migration"). No Nightscout
  strings are shown: a role is only its permission matrix.
- **Tokens and users** with their roles and the resulting permissions as a read-only matrix, and roles "added
  during migration" marked as such, with a one-click remove.
- That **there are no default roles**: the create forms for tokens and users require choosing roles and say that
  the credential can do exactly what those roles allow, nothing more.
- **Public read**: off by default, the role it uses, and a permanent warning while it's on.
- The **legacy API secret**: that it can do everything a Nightscout admin could, with the warning and the
  replacement path from ADR 0003.

### 8. Migration

Following D4:

- Every stored role, and every built-in role a subject or the default roles refer to, becomes a t1scout role
  named **`legacy-<name>`** (`legacy-admin`, `legacy-readable`, `legacy-careportal`, …), marked "created during
  migration", holding the explicit permissions §4 gives its strings. The strings themselves are not kept; the
  migration report lists, per role, the strings it had, the permissions it got and the strings that granted
  nothing. The `legacy-` prefix shows at a glance which roles came from Nightscout and should be replaced by
  roles made from templates.
- **Exception: roles a client manages by name keep their name.** Today that is only `aaps-client`, which AAPS
  creates and recognises by name (§5). It is migrated as `aaps-client` with explicit permissions, origin "created
  by a client", so AAPS client control keeps working after migration. A source role that is already named
  `legacy-<something>` keeps its name.
- Each subject becomes a token with the translated role names (`readable` → `legacy-readable`, `aaps-client`
  unchanged). The source's default roles are added to it as their `legacy-` roles, marked "added during
  migration", **unless the token's own roles already hold every permission they would add**. This keeps
  `aaps-client` tokens recognisable to AAPS on the shipped `readable` default (§5) and avoids noise.
- Anonymous access on a public source site is handled as in D4: follower tokens (recommended) or public read with
  the source's default roles (as `legacy-` roles) as its role.

### Later

Scopes on a token, such as "only the last 24 hours" for watches, are out of scope here. They would narrow a
permission, never add one, so they fit this model without changing it.

## Consequences

- Every check in the server is a lookup of one explicit permission; Shiro matching lives in one translation module
  used by the v2 API, `verifyauth` and migration, and is tested against the tables above.
- Templates give each surveyed client a working role without granting more than it uses; a too-narrow role shows
  up as a 401/403, not as a silent leak.
- No Shiro string is stored anywhere, so nothing inside t1scout can match by wildcard. Roles from Nightscout are
  visibly `legacy-*` and hold explicit permissions like any other role.
- AAPS client control works unchanged because the generated strings equal the list AAPS writes; a compatibility
  test guards this, since a mismatch would make AAPS rewrite its role on every sync.
- Adding a resource later doesn't change any existing role, because nothing is granted by pattern inside t1scout.
  A client role holds what its strings gave when it was written: `*:*:read` picks up a new resource only when the
  client writes the role again.
- Users coming from Nightscout lose "every token can read everything"; migration makes that explicit instead.
