# Migration report and audit entries

What the owner is told after each run, and what the audit log records. The report is how the owner can trust
that nothing was lost ([principle 3](README.md#principles)), so its counts are tested as strictly as the data.

## Delivery and access

| ID | Behaviour | Why / source |
|---|---|---|
| mig-rep-001 | Every run (first run, re-run, sync round with changes, cutover) produces a report. The wizard shows it, it can be downloaded as JSON, and it is kept with the import. A sync round that wrote no document keeps no run record at all, whatever its result (its report is returned once and then gone); its run id is never given to another run. | #203 (a report per collection) |
| mig-rep-002 | The preview (mig-run-002 step 3) is a report too: the same structure, with planned rather than performed writes. | Owner confirms before writing. |
| mig-rep-003 | Viewing or downloading a report needs `import:run`. | ADR 0005 §1 |

## Contents

| ID | Behaviour | Why / source |
|---|---|---|
| mig-rep-010 | **Run**: source kind (API, v1 JSON, mongoexport, MongoDB), fidelity level (README, [Fidelity levels](README.md#fidelity-levels)), source Nightscout version and "version not tested" (mig-src-007), who ran it, start and end time, result (complete, cancelled, failed with the cause from mig-src-001). | |
| mig-rep-011 | **Per collection**: documents read, inserted, updated, unchanged, skipped, conflicts, soft-deleted among them, deletions applied (mig-sync-020). For each collection, read = inserted + updated + unchanged + skipped + conflicts. A test checks this sum. | Principle 3; #203 (report counts match the input) |
| mig-rep-012 | **Skips by reason**, each with the collection and `_id` (or file and position) of every affected document: duplicate id (mig-id-002), unsupported `_id` (mig-id-003), missing `_id` (mig-id-004), unsupported value type with its BSON type name (mig-export-016), too large or deep (mig-src-004), not valid JSON (mig-export-004), conflict (mig-id-015), uncastable modelled field (mig-rep-013), over a size cap (ADR 0006 §7, e.g. `extra` of a `settings` document, mig-doc-016). **Fidelity losses** (mig-api-030…035), each with the number of documents it may affect. | |
| mig-rep-013 | **Uncastable modelled fields**: documents skipped because a modelled field couldn't be cast to its column type ([ADR 0006](../adr/0006-storage-schema.md) §5), e.g. an entry with an unparsable `date`, each with collection, `_id`, field and reason, never the value (mig-rep-030). Non-numeric `srvModified`/`srvCreated` values imported as absent (mig-doc-002), and food fields that can't be cast and are imported as absent (mig-doc-014), are listed the same way, per field, without skipping the document. | mig-doc-010, mig-doc-002, mig-doc-014 |
| mig-rep-014 | **Ignored input**: collections or files not migrated (mig-src-002, mig-export-003). | |
| mig-rep-020 | **Roles**: for each source role its name, its t1scout name, the strings it had, the permissions it got and the strings that granted nothing. Also conflicts that stopped the access step (mig-role-006). | ADR 0005 §8; mig-role-005 |
| mig-rep-021 | **Tokens**: count migrated, roles added during migration per token, tokens created without a value (mig-token-012), role names that match no role (mig-token-005), skipped subjects (mig-token-006), and the expiry date of legacy credentials. | mig-token-*; D1 |
| mig-rep-022 | **Credentials**: whether the API secret was imported, whether it was verified (mig-cred-006), legacy or not, its expiry date (mig-cred-002), and which secret stayed when t1scout already had one (mig-cred-004). | D1, D2 |
| mig-rep-023 | **Site settings**: the values applied (units, thresholds, site name, default roles), the choice for a public source site (mig-set-003), and the names of the settings not migrated (mig-set-004). | #209 |
| mig-rep-024 | **Next steps**: legacy credential expiry date, which clients still use the old site (mig-sync-004), legacy flags to review (#213), and after cutover what is left to do at the old site (mig-cut-004). | |

## Privacy

| ID | Behaviour | Why / source |
|---|---|---|
| mig-rep-030 | Reports name documents only by collection and `_id`, or by file and position. They never contain document values, the API secret, token values (not even in part), the MongoDB URL, the source URL's credentials or query string, or raw driver or HTTP error text. A test runs an import whose source holds marker values and checks that no report or log contains them. | [Principle 5](README.md#principles); #206 (the URL does not appear in logs or the report) |
| mig-rep-031 | The same holds for logs written during a run. | AGENTS.md (no health data or secrets in logs) |

## Audit log

| ID | Behaviour | Why / source |
|---|---|---|
| mig-rep-040 | Each run records **one** audit entry for the data, not one per document: action `import`, who, when and the target `run <id> <source kind>`. The entry is written with the run's first imported document, so imported data is never committed without it; a run that writes nothing records it when the run ends, and a run interrupted before its first write gets it when t1scout recovers the run (with the run's actor and no client IP). Result and counts per collection are in the run record the entry names, not in the append-only log. Sync rounds that changed nothing record none; the sync status shows them (mig-sync-005). | ADR 0003 (imports are audited); a round every few minutes must not flood the log. |
| mig-rep-041 | Each role, token, credential and settings change made by migration records its own audit entry (mig-cred-007, mig-set-006), linked to the run's entry. | ADR 0003, ADR 0005 §2 |
| mig-rep-042 | Turning sync on or off, cutover, and every read of the stored sync credential are audited (mig-sync-003, mig-cut-001). | D3 (reads of encrypted credentials are audited) |
| mig-rep-043 | Audit entries follow mig-rep-030. | |

## Unknowns

- U-mig-14: How long reports are kept (they list document ids, which are not health values but are personal
  data of a kind), and whether deleting a run's audit entry is ever possible. The audit log is append-only
  (ADR 0003). Proposed: reports are kept until the owner deletes them, and deleting a report doesn't touch the
  audit log.
