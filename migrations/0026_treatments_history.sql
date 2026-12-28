-- Treatments history index (ADR 0006 §2, #127.5c). Created by the first query that uses it.
-- Sort indexes end in `id`. v3 history searches modified_at and orders by modified_at, id.
-- The same index serves MAX(modified_at) for v3 lastModified (v3-history-022).
CREATE INDEX treatments_modified_at ON treatments(modified_at, id);
