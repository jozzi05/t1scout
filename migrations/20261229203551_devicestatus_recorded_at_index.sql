-- Age delete and later created_at sort: covering index on recorded_at, then id.
CREATE INDEX devicestatus_recorded_at ON devicestatus(recorded_at, id);
