-- What the models wrote. A row never changes, except that it may turn out to be broken: a fix is a
-- new row, so a UI that works with its data keeps the code it has.
CREATE TABLE designs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Whose UIs may use it: the code may have something of the data it was written for in it.
    user_id INTEGER NOT NULL,
    -- What it was written for (see `Request::key`).
    key TEXT NOT NULL,
    html TEXT NOT NULL,
    -- It failed when it ran, so it isn't used for another UI.
    broken INTEGER NOT NULL DEFAULT 0,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    effort TEXT,
    input_tokens INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    took_ms INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX designs_key ON designs (user_id, key, id);

-- The UIs in the chats.
CREATE TABLE uis (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- What the agent keeps with it, and the page asks for it by.
    reference TEXT NOT NULL UNIQUE,
    user_id INTEGER NOT NULL,
    description TEXT NOT NULL,
    -- The data it was made with, JSON. The page has it from the chat; a fix needs it here.
    input TEXT NOT NULL,
    key TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('making', 'ready', 'failed')),
    -- What it shows, or showed when it broke.
    design_id INTEGER REFERENCES designs (id),
    -- How many times its design broke and was written again, since it was made or tried again.
    fixes INTEGER NOT NULL DEFAULT 0,
    -- Why it failed, for the user.
    error TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
