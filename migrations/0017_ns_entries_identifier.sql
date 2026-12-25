-- Identifier lookup for v3 addressing (v3-common-051, #126.2). Partial: `=` implies IS NOT NULL.
CREATE INDEX ns_entries_identifier ON ns_entries(identifier) WHERE identifier IS NOT NULL;
