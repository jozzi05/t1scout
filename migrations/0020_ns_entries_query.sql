-- Nightscout entries query indexes (#126.4). Partial: `=` implies IS NOT NULL.
-- Trio filters `id` (`client_id`) and `dateString` (`date_string_at`).
CREATE INDEX ns_entries_client_id ON ns_entries(client_id) WHERE client_id IS NOT NULL;
CREATE INDEX ns_entries_date_string ON ns_entries(date_string_at) WHERE date_string_at IS NOT NULL;
