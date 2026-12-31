-- Values other packages, sessions and people attach to tasks under names (see `metadata.rs`).
CREATE TABLE task_metadata (
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (task_id, name)
);
