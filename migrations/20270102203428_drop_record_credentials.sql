-- #537 (KD-97): remove `token` and `secret` from the top level of every stored `extra` and device-status
-- `original`, where v1 writes stored them as unknown fields before the fix. Readers already hide them, so the
-- rendered documents don't change: no clock tick, change event or audit entry. Other keys keep their order. An
-- `extra` left empty becomes NULL (what `Extra` writes); `original` stays `{}`. Only rows holding a key are
-- rewritten. Measured on 1 000 000 `ns_entries` rows: 0.3 s when none holds them, 2.3 s when every row does.

-- Zero the bytes each UPDATE frees: by default SQLite leaves them in the page, where the old values stay readable in
-- the file and in copies of it. Works inside the migration's transaction. Stray copies
-- already in free space (earlier deletes, rewrites, page splits) stay until a VACUUM, which can't run here.
PRAGMA secure_delete = ON;

UPDATE ns_entries
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_treatments
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_profile
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_profile_store
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_profile_schedule
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_activity
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_food
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_app_settings
   SET extra = CASE WHEN json(jsonb_remove(extra, '$.token', '$.secret')) = '{}' THEN NULL
                    ELSE jsonb_remove(extra, '$.token', '$.secret') END
 WHERE json_type(extra, '$.token') IS NOT NULL OR json_type(extra, '$.secret') IS NOT NULL;

UPDATE ns_devicestatus
   SET original = jsonb_remove(original, '$.token', '$.secret')
 WHERE json_type(original, '$.token') IS NOT NULL OR json_type(original, '$.secret') IS NOT NULL;

PRAGMA secure_delete = OFF;
