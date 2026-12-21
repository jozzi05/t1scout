# Access: roles, tokens, credentials and site settings

How Nightscout's roles, subjects, API secret, access tokens and site settings become t1scout roles, tokens,
legacy credentials and site settings. The decisions this file applies are [ADR 0003](../adr/0003-auth-and-audit.md)
(amendment 2026-12-19), [ADR 0005](../adr/0005-roles-and-permissions.md) §4, §5 and §8, and the auth spec's
[Decisions](../api/auth.md#decisions) D1–D4. This file adds the cases they leave open, and the IDs tests cite.

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`) or auth spec IDs. `auth/storage` =
`lib/authorization/storage.js`.

## Roles

| ID | Behaviour | Why / source |
|---|---|---|
| mig-role-001 | The source roles are every stored role, plus each built-in role (`admin`, `denied`, `status-only`, `readable`, `careportal`, `devicestatus-upload`, `activity`) that a subject or the default roles name and that no stored role of the same name replaces. Built-in roles nobody names are not created. | auth-role-001, `auth/storage:231-239,264-269`; ADR 0005 §8 |
| mig-role-002 | Each source role becomes a t1scout role named **`legacy-<name>`**, origin "created during migration", holding the permissions ADR 0005 §4 (Rule grants) gives its strings. The strings are not stored. | ADR 0005 §4, §8 |
| mig-role-003 | **`aaps-client`** keeps its name, with origin "created by a client", so AAPS still finds its role by name. | ADR 0005 §5, §8 |
| mig-role-004 | A source role already named `legacy-<something>` keeps its name. | ADR 0005 §8 |
| mig-role-005 | Strings that grant nothing (`api:pebble:read` alone, `notifications:loop:push`, a typo, …) are dropped and listed for their role in the report, next to the strings the role had and the permissions it got. No string grants a t1scout-only permission, not even `*`. | ADR 0005 §4, §6, §8 |
| mig-role-006 | **Name conflicts stop the access step before anything is written**: two source roles that would get the same t1scout name (`x` and `legacy-x`), or a t1scout role of that name that migration did not create. The data collections are still imported; the report names the conflict, and the owner resolves it (renames the t1scout role, or the role on the old site) and runs again. | Decision 6 in the [README](README.md#decisions-for-the-maintainer); a token must not end up with another role's permissions. |
| mig-role-007 | A stored role keeps its `_id`, `notes` and `created_at`. A built-in role has none and gets a new `_id`. | AAPS writes its role back by `_id` with `PUT /roles` (auth-v2-004; ADR 0005 §5). |
| mig-role-008 | On a re-run, a role migration created is matched by its source `_id` (built-in roles by name) and updated to the current translation, unless it was changed in t1scout since. Then it is a conflict and is reported (as mig-id-015). | Idempotency (mig-id-013) |

## Subjects and tokens

| ID | Behaviour | Why / source |
|---|---|---|
| mig-token-001 | Each subject becomes a t1scout token with the same `_id`, `name`, `notes` and `created_at` (the last is absent over the API, mig-api-035). | AAPS deletes client subjects by `_id` (`DELETE /subjects/{_id}`, auth-v2-005); the token value is derived from `_id` (mig-token-010). |
| mig-token-002 | Its roles are the subject's role names, translated as in mig-role-002…004 (`readable` → `legacy-readable`, `aaps-client` unchanged), **in the same order**. | AAPS recognises its client tokens by `roles == ["aaps-client"]` (ADR 0005 §5). |
| mig-token-003 | The source's default roles (mig-set-001) are added to each token as their `legacy-` roles, marked "added during migration", **unless the token's own roles already hold every permission they would add**. | D4; ADR 0005 §8 |
| mig-token-004 | A subject document that still carries stored `accessToken`, `accessTokenDigest` or `digest` fields (written by older versions) has them dropped, never stored and never compared. Nightscout itself ignores them and derives the values again. | `auth/storage:52-58,278-284` |
| mig-token-005 | A role name on a subject that matches no source role grants nothing in Nightscout. It is kept on the token as `legacy-<name>`, still granting nothing, and listed in the report (U-mig-10). | auth-role-002; ADR 0005 §5 (a subject may name a role that doesn't exist) |
| mig-token-006 | A subject without a string `name` is skipped and reported; Nightscout skips it on load too. | auth-token-009 |
| mig-token-010 | Each token's value is **re-derived** from the API secret and the subject's `_id` exactly as Nightscout does: `<name, lower-cased, non-word characters removed, first 10>-<first 16 hex of sha1(sha1hex(secret) + _id)>`. Over the API, every derived value must equal the `accessToken` that `GET /subjects` served (mig-api-013). One mismatch stops the token step with nothing written, because it means the secret or the derivation is wrong. | auth-token-003, D2; `auth/storage:286-291` |
| mig-token-011 | Tokens are stored as legacy credentials: a keyed hash for checking, plus the encrypted copy that `GET /api/v2/authorization/subjects` serves back to AAPS. They expire **90 days** after migration, with notices and rotation (#171). | D1, D2, D3 |
| mig-token-012 | Without the API secret (a MongoDB or file source where the owner doesn't give it), tokens are created with their names and roles but **no value**, shown as "needs a new token". Each device must then be given a new token. The report says so before the owner confirms (mig-run-002). | Values can't be derived without the secret. |
| mig-token-013 | Nightscout JWTs are never imported. Clients exchange their token for a t1scout JWT at `/api/v2/authorization/request/{token}` on their next request (auth-jwt-001). | auth spec, compatibility table (JWT key per installation) |

## Credentials

| ID | Behaviour | Why / source |
|---|---|---|
| mig-cred-001 | The owner gives the **plain API secret**: required for the API source (mig-api-002), asked for (but optional, mig-token-012) for MongoDB and file sources. | D2 |
| mig-cred-002 | A secret under 12 characters is refused: Nightscout never accepted one (auth-secret-002). 12–31 characters → kept as a **legacy** secret that expires 90 days after migration. 32 or more → kept as the site's API secret without a migration deadline. | D1; ADR 0003 (32-character minimum) |
| mig-cred-003 | The secret is stored only as keyed hashes of its SHA-1 and SHA-512 digests (D2). The plain value lives in memory for the run only, and is never logged, stored, put in the report or the audit log, or shown back. | D2; #208 |
| mig-cred-004 | If t1scout already has an API secret (bootstrapped from `API_SECRET`) and it differs from the imported one, the owner chooses which stays. Devices configured with the other one will need reconfiguring, and the wizard names that consequence. | D2 (database is the source of truth) |
| mig-cred-005 | Storing the secret doesn't turn on the `api-secret` legacy surface. Whether it is enabled is decided in the wizard's client and flags step (#213, ADR 0002 amendment). | ADR 0002 amendment |
| mig-cred-006 | The secret is checked against the source: over the API by mig-api-003. With a MongoDB or file source, if the owner also gives the site URL, the same check runs. Otherwise the secret can't be verified (U-mig-9), and the owner types it twice. | #204 |
| mig-cred-007 | Every credential and role created or changed by migration records an audit entry (linked to the run's entry, [mig-rep-041](report.md#audit-log)). | ADR 0003 |

## Site settings

| ID | Behaviour | Why / source |
|---|---|---|
| mig-set-001 | From `status.json` `settings` (v1-status-030…036): **units** → mmol/L when the value contains `mmol` in any case, otherwise mg/dL (Nightscout's own test, `lib/settings.js:295`). **Thresholds** `bgHigh`, `bgTargetTop`, `bgTargetBottom`, `bgLow` → t1scout's thresholds unchanged, as they are already mg/dL (v1-status-033). **`customTitle`** → site name. **`authDefaultRoles`** → the default roles, split on comma, space or colon. The split value includes `careportal` when the site ran with `TREATMENTS_AUTH=off`. | v1-status-032…034, auth-role-003…004, `lib/server/env.js:206-209` |
| mig-set-002 | Without `status.json` (mig-export-006, mig-mongo-007), the wizard asks for units, thresholds (entered in the chosen unit, stored in mg/dL), site name and default roles (proposed: `readable`, Nightscout's default, auth-role-003). | D4 ("or asked for when importing a dump") |
| mig-set-003 | **A public source site** (default roles that grant any read): the wizard offers follower tokens (recommended) or public read with the default roles' `legacy-` role(s) as its role and the permanent warning. Default roles that grant nothing (`denied`, empty) need no choice. | D4; ADR 0005 §2, §8 |
| mig-set-004 | Other `status.json` settings (alarms, time format, language, plugins, …) are not migrated. The report lists their names (U-mig-11). | #209 scope: units, thresholds, site name, public read |
| mig-set-005 | Settings are applied by the first run. A later run shows differences from the current site settings and changes nothing without the owner's confirmation. | Settings changed in t1scout must not be overwritten silently. |
| mig-set-006 | Every settings change records an audit entry. | ADR 0003 |

## Unknowns

- U-mig-9: With a MongoDB or file source and no reachable site, nothing can confirm the API secret: subjects
  store no token to compare against (mig-token-004). A typo makes every migrated token wrong, and that shows up
  only when devices fail. Proposed: type it twice, and the report says it was unverified.
- U-mig-10: A subject's role name that matches no role (mig-token-005): translate it to `legacy-<name>` (proposed,
  consistent with mig-role-002) or keep it as given? Neither grants anything; translating avoids a later t1scout
  role of the plain name silently granting permissions to a migrated token.
- U-mig-11: Which further settings the wizard should offer to carry over (language, time format, alarm
  thresholds and snooze times, `customTitle` vs `TITLE`). They depend on t1scout's own settings model, which is
  not decided yet.
