-- Where a session's open work starts (see `runs/fold.rs`): its first message. NULL without one, e.g.
-- in a session that doesn't work in branches.
ALTER TABLE sessions ADD COLUMN open_from INTEGER;
