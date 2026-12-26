-- Comments on passages of pages. They're beside the page: not in its Markdown, its versions or the
-- search.

-- A thread is about a piece of a page's text, which is found again by the text itself and what's
-- around it (the frontend's comments/anchor.ts), as the page changes without the threads knowing.
CREATE TABLE threads (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id          INTEGER NOT NULL REFERENCES pages (id),
    -- The text as it was last seen in the page, with some of the text before and after it, and how
    -- far into the page it was, to tell apart places that are alike.
    quote            TEXT NOT NULL,
    prefix           TEXT NOT NULL,
    suffix           TEXT NOT NULL,
    position         INTEGER NOT NULL,
    -- The same as it was when the thread was started: what it's about once the text is gone, and
    -- what comes back when the page goes back in its history.
    original_quote   TEXT NOT NULL,
    original_prefix  TEXT NOT NULL,
    original_suffix  TEXT NOT NULL,
    created_at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    -- Set while it's resolved, with who did it, as in the versions.
    resolved_at      TEXT,
    resolved_by      TEXT,
    resolved_package TEXT,
    resolved_session INTEGER
);

CREATE INDEX threads_page ON threads (page_id);

-- A thread always has one: it goes with its last comment.
CREATE TABLE comments (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id  INTEGER NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    body       TEXT NOT NULL,
    -- Who wrote it: the system's user, and the package and its session that acted for them, if any.
    user_id    INTEGER NOT NULL,
    username   TEXT NOT NULL,
    package    TEXT,
    session_id INTEGER,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    edited_at  TEXT
);

CREATE INDEX comments_thread ON comments (thread_id);
