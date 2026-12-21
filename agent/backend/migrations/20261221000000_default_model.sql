-- The model new sessions start with, for everyone (see `automations::choose_model` and the chat
-- page). Null means no default: a new session gets the model its user used last. The effort may be
-- null with a model, meaning the model's default.
ALTER TABLE settings ADD COLUMN default_provider TEXT;
ALTER TABLE settings ADD COLUMN default_model TEXT;
ALTER TABLE settings ADD COLUMN default_effort TEXT;
