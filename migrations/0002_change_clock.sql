-- Change cursor (ADR 0006 §6): one row, ticked inside every write transaction.
CREATE TABLE change_clock (
    id   INTEGER PRIMARY KEY CHECK (id = 1),
    last INTEGER NOT NULL CHECK (last >= 0)
) STRICT;

INSERT INTO change_clock (id, last) VALUES (1, 0);
