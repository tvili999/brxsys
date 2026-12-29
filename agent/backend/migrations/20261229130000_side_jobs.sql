-- For a side job (see `runs/side_job.rs`): the last message of its parent that it knows. What its model
-- gets starts with the parent's messages up to that one. NULL for every other session.
ALTER TABLE sessions ADD COLUMN branch_at INTEGER;
