# Continuous sync and cutover

After the first run, t1scout can keep pulling changes from the old site so the owner can move clients one at a
time. **Cutover** is the moment the owner says all clients have moved: the last round runs, sync stops, and
migration forgets the source.

Citations: `path:line` at Nightscout **v15.0.9** (`c6a0d8e`) or API spec IDs. `coercion` =
`lib/server/query-coercion.json`, `srv-dates` = `lib/server/srv-dates.js`.

## Continuous sync

| ID | Behaviour | Why / source |
|---|---|---|
| mig-sync-001 | Sync reads over the **Nightscout API only**. The first run may come from any source; sync then matches documents by identity (mig-id-006), so it continues from MongoDB or export imports too. The MongoDB URL is never kept (mig-mongo-003). | Decision 5 in the [README](README.md#decisions-for-the-maintainer) |
| mig-sync-002 | Sync starts when the owner turns it on after the first run. A **round** runs every sync interval (proposed default 5 minutes, U-mig-12). A round is a run: one at a time (mig-run-003), checkpointed, idempotent. | #210 |
| mig-sync-003 | While sync is on, the source URL and credential (API secret, and admin token if given) are stored **encrypted** with the key kept outside the database (as for D3), readable only by the sync task. They are deleted at cutover or when sync is turned off. Turning sync on or off and every read of the stored credential are audited. | mig-src-006 exception; D3 |
| mig-sync-004 | **Sync is one-way.** Nothing is written to the old site (mig-src-003), and documents clients write to t1scout are not copied there. The wizard and the cutover guide (#214) therefore say: move reading clients (followers, watches, reports) at any time, and move clients that **upload** only at cutover. | Two-way sync between two servers with different clocks is out of scope. |
| mig-sync-005 | The sync status shows: on or off, the time of the last successful round, documents changed in it, open conflicts, and the cause of the last failure (the categories of mig-src-001). A failed round doesn't stop t1scout, and the next round retries. Failures that continue for an hour notify the owner. | #210 (status shown) |

## What a round reads

| ID | Behaviour | Why / source |
|---|---|---|
| mig-sync-010 | entries, treatments, devicestatus, profile: documents with `srvModified` greater than the round's cursor. The query uses v1 `find[srvModified][$gt]` (a typed integer for these four collections) once for valid and once for `isValid=false` documents, or v3 `history` with an admin token (mig-api-020). | `coercion:100-101,123-124,138-139,165-166`, v1-query-090, v3-history-002, v3-history-011 |
| mig-sync-011 | The cursor is the largest source `srvModified` seen. Each round reads again from a **margin** before it (proposed 60 s), because a document stamped just before the cursor can be committed after a later one was read. Documents read twice are unchanged (mig-id-013). | `srv-dates:23-31,53-58`: stamps are unique and increasing, but stamping and committing are separate steps. |
| mig-sync-012 | food has no v1 filter and activity has no server dates. Each round reads all of food and the recent activity window (U-mig-13). | `lib/server/food.js:163-168`; `lib/server/activity.js:21-55`; `coercion:6` |
| mig-sync-013 | The v3 `settings` collection is synced only with an admin token (mig-api-021), through v3 history. | v3-history-001 |
| mig-sync-014 | Roles and subjects are read whole each round. New ones are migrated as in [access.md](access.md); changes are applied as mig-role-008; a subject deleted at the source revokes its migrated token unless that token was changed in t1scout since. | AAPS client control creates and deletes subjects on the old site (auth-v2-004…005). |
| mig-sync-015 | Every write a round makes gets a fresh `srvModified` (mig-id-012), and conflicts follow mig-id-015. | v3 history clients reading t1scout don't miss changes. |

## Deletions

| ID | Behaviour | Why / source |
|---|---|---|
| mig-sync-020 | **Hard deletes at the source** (v1 `DELETE`, which most uploaders use) leave nothing to read. Each round lists the identities of source documents in the recent window (the last 4 days, the window in which v1 deletes without a date filter act, v1-query-060) and compares them with the documents migration wrote in that window. A document missing at the source is **soft-deleted** in t1scout (`isValid: false`, fresh `srvModified`): v3 history clients learn of it and it can be restored. It is reported, and skipped if it was changed in t1scout since (mig-id-015). | Decision 2 in the [README](README.md#decisions-for-the-maintainer); v3-common-056, v3-history-005 |
| mig-sync-021 | Soft deletes at the source (`isValid: false`, from v3 or the websocket) arrive through the cursor as ordinary changes. | v3-doc-061, mig-sync-010 |
| mig-sync-022 | At cutover the comparison of mig-sync-020 covers every document, not just the recent window (mig-cut-002). | Deletes of older documents (by `_id`) are caught at least once. |

## Cutover

| ID | Behaviour | Why / source |
|---|---|---|
| mig-cut-001 | Cutover is an explicit owner action in the migration screen, after a checklist (clients moved, uploaders pointed at t1scout; the guide is #214). It can't be undone. | #210 (stop at cutover) |
| mig-cut-002 | Cutover runs a last round and then a **full comparison**: every collection's identities and counts at the source against t1scout, with deletes as mig-sync-020 over every document. The final report follows. | Last chance to catch differences. |
| mig-cut-003 | Then sync stops for good: the stored source URL and credential (mig-sync-003) and migration's bookkeeping (mig-id-010) are deleted. Importing again from that source afterwards is refused, except into an empty t1scout. | Nothing about the old site is kept that isn't needed. |
| mig-cut-004 | Nothing changes at the source. The final report tells the owner what is left to do there: stop the old site's uploaders and site, and remember that its API secret and tokens still work **on the old site** until it is shut down or its secret changed. | mig-src-003; the old site still holds health data. |
| mig-cut-005 | The 90-day expiry of migrated legacy credentials (D1) counts from the **first run**, not from cutover, so a sync left on doesn't extend legacy credentials. | D1 ("90 days after migration") |

## Unknowns

- U-mig-12: Default sync interval (5 minutes proposed: uploaders send every 1–5 minutes, and a follower on
  t1scout should not lag more than one reading), and whether the 4-day window of mig-sync-020 is enough. xDrip+
  and AAPS delete by `_id`, which may be older than 4 days (v1-treatments-050).
- U-mig-13: `food` (read whole each round) and `activity` (no `srvModified`; recent window by `created_at`)
  have no change cursor. Is a whole read of food per round acceptable for large food databases? Do activity
  changes older than the window matter?
