-- Other packages find tasks by a metadata value (see `task_lookup.rs`).
CREATE INDEX task_metadata_by_value ON task_metadata (name, value);
