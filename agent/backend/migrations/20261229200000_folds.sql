-- Folded work (see `folds.rs`): messages of a session that its model gets as their requests, answers and
-- a note. The messages stay as they are.
CREATE TABLE folds (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    -- What the model knows it by, counted in the session.
    number INTEGER NOT NULL,
    first_message INTEGER NOT NULL,
    last_message INTEGER NOT NULL,
    -- The message that came when it was folded.
    folded_before INTEGER NOT NULL,
    note TEXT NOT NULL,
    -- The package UIs made in it, a line each.
    uis TEXT NOT NULL,
    -- About how many tokens it took, and takes now.
    tokens_before INTEGER NOT NULL,
    tokens_after INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    -- When the user unfolded it: the model gets the messages again.
    unfolded_at TEXT,
    UNIQUE (session_id, number)
);
