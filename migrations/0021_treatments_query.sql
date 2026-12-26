-- Treatments query indexes (ADR 0006 §2, #127.5a). Created by the first query that uses them.
-- Sort indexes end in `id`. Default v1 list and the 4-day created_at window search occurred_at.
-- History's modified_at index arrives with 127.5c.
CREATE INDEX treatments_occurred_at ON treatments(occurred_at, id);
