-- Activity read index (ADR 0006 §2, #132b). Created by the first query that uses it.
-- `(occurred_at, id)` serves Reporter-style time-range reads and the default `occurred_at DESC, id DESC` order.
-- No `kind` index: a kind filter is applied to the rows in the occurred_at range. No `modified_at` index: this
-- slice has no modified_at query.
CREATE INDEX activity_occurred_at_id ON activity(occurred_at, id);
