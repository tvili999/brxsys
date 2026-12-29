-- "Work in branches": whether the session's model may give a subagent the whole conversation (a side
-- job, see `runs/side_job.rs`). It counts from the next run on; a subagent never has it.
ALTER TABLE sessions ADD COLUMN work_in_branches INTEGER NOT NULL DEFAULT 0;
-- What new sessions start with.
ALTER TABLE settings ADD COLUMN work_in_branches INTEGER NOT NULL DEFAULT 0;
