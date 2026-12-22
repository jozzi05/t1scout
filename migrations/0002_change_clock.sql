-- Change cursor (ADR 0006 §6): one row, advanced by one block of stamps per write transaction.
-- Stamps stay below 10000-01-01T00:00:00Z (253402300800000 ms, `EpochMillis::HTTP_DATE_LIMIT`): v3 history sends the
-- largest stamp as an HTTP date (`Last-Modified`), which cannot express later instants.
CREATE TABLE change_clock (
    id   INTEGER PRIMARY KEY CHECK (id = 1),
    last INTEGER NOT NULL CHECK (last >= 0 AND last < 253402300800000)
) STRICT;

INSERT INTO change_clock (id, last) VALUES (1, 0);
