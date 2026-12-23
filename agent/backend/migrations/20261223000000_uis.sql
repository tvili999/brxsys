-- UIs of packages the agent made for its replies with `ui_create` (see `uis.rs`). A reply shows one
-- with a link to `brx-ui:<id>`. AUTOINCREMENT, so a reference left in a conversation never points
-- at a later one.
CREATE TABLE uis (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    -- The `ui_create` call that made it.
    call_id TEXT NOT NULL,
    package TEXT NOT NULL,
    name TEXT NOT NULL,
    -- What it's shown with, JSON.
    params TEXT NOT NULL,
    -- As its package defined it then: its page, the ways it can be shown (a JSON array of `inline`
    -- and `block`), and whether the user answers it.
    path TEXT NOT NULL,
    display TEXT NOT NULL,
    answers INTEGER NOT NULL,
    -- What the user answered, JSON; NULL until they do.
    answer TEXT,
    answered_at TEXT,
    -- The session waits for its answer: its last reply shows it, and nothing was said since.
    waiting INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX uis_session ON uis (session_id, id);

-- Set on a queued answer of a UI: which one, so it's sent marked as such.
ALTER TABLE queued_messages ADD COLUMN ui_id INTEGER REFERENCES uis (id) ON DELETE CASCADE;
