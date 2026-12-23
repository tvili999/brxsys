-- The agent sessions started from the watch page, by environment, so the page can offer to go on
-- with one. The agent keeps the sessions themselves; a row whose session is gone is dropped when
-- it's noticed.
CREATE TABLE sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    environment TEXT NOT NULL,
    -- The agent's id of the session.
    session_id INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (user_id, session_id)
);

CREATE INDEX sessions_environment ON sessions (user_id, environment);
