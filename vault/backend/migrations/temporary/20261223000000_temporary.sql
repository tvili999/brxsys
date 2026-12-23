-- Entries that delete themselves. As in vault.db, only what finds one is plain: its description
-- and fields are sealed in body, bound to the row's id.
CREATE TABLE entries (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    body BLOB NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    -- Unix time, in seconds. From then on it's as good as gone, deleted or not.
    expires_at INTEGER NOT NULL
);

CREATE INDEX entries_expires_at ON entries (expires_at);

-- File fields' contents, sealed and bound to the row's id. They go with their entry.
CREATE TABLE files (
    id TEXT PRIMARY KEY,
    entry_id TEXT NOT NULL REFERENCES entries (id) ON DELETE CASCADE,
    content BLOB NOT NULL
);

CREATE INDEX files_entry_id ON files (entry_id);
