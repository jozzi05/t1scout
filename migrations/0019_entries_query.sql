-- Entries query indexes (ADR 0006 §2, #126.4). Created by the first query that uses them.
-- Sort indexes end in `id`. History searches `modified_at`; date windows search `measured_at`;
-- a kind + measured_at filter searches `kind, measured_at`.
CREATE INDEX entries_modified_at ON entries(modified_at, id);
CREATE INDEX entries_measured_at ON entries(measured_at, id);
CREATE INDEX entries_kind_measured_at ON entries(kind, measured_at, id);
