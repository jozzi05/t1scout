-- Core index for food::find_occurred_at (v3 food fallback, #130). Not dropped with the Nightscout layer.
CREATE INDEX food_occurred_at ON food(occurred_at, id);
