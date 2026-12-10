-- The model router (see `router.rs`): a session's phase is the tier its auto model's requests go
-- to (`plan` or `implement`; NULL until its first one), and `next_phase` the tier the user chose
-- for its next request, until that request is made.
ALTER TABLE sessions ADD COLUMN phase TEXT;
ALTER TABLE sessions ADD COLUMN next_phase TEXT;
-- What answered a reply (see `providers::ServedBy`), as JSON: the provider and model, and the
-- route and tier when it was asked through them. NULL for other messages, and replies from before.
ALTER TABLE messages ADD COLUMN served_by TEXT;
