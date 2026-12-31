-- The note of a session's open work, ready for when it's folded.
CREATE TABLE fold_notes (
    session_id INTEGER PRIMARY KEY REFERENCES sessions (id) ON DELETE CASCADE,
    first_message INTEGER NOT NULL,
    last_message INTEGER NOT NULL,
    note TEXT NOT NULL,
    -- What wrote it, which has read the work.
    provider TEXT NOT NULL,
    model TEXT NOT NULL
);

-- The calls to a session's model that folding took, with what each cost.
CREATE TABLE fold_calls (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    -- `start`, `note` or `decide`.
    purpose TEXT NOT NULL,
    -- The start of what it answered, or why it failed.
    answer TEXT NOT NULL,
    -- JSON, as on a reply; NULL when the provider didn't say.
    usage TEXT,
    served_by TEXT,
    ms INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX fold_calls_session ON fold_calls (session_id, id);
