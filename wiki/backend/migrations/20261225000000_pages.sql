-- The ids are never reused (AUTOINCREMENT): links, versions and later comments keep pointing at
-- the page they were made for.

CREATE TABLE pages (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id  INTEGER REFERENCES pages (id),
    -- The place among its siblings, from 0. A deleted page keeps the one it had.
    position   INTEGER NOT NULL,
    title      TEXT NOT NULL,
    content    TEXT NOT NULL DEFAULT '',
    -- The number of its latest version, which a save must name.
    version    INTEGER NOT NULL DEFAULT 0,
    -- Set on the deleted page only; its subpages are hidden because they're under it, so
    -- restoring it brings back exactly what went with it.
    deleted_at TEXT,
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_by TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX pages_parent ON pages (parent_id, position);

-- Each change of a page, with the page as it was after it.
CREATE TABLE versions (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id    INTEGER NOT NULL REFERENCES pages (id),
    -- Counts the page's saves. Autosaves merged into one version take the latest save's number, so
    -- numbers can be missing, and a save based on an earlier one of them is still seen as stale.
    number     INTEGER NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('create', 'edit', 'rename', 'move', 'delete', 'restore')),
    summary    TEXT NOT NULL,
    title      TEXT NOT NULL,
    content    TEXT NOT NULL,
    parent_id  INTEGER REFERENCES pages (id),
    position   INTEGER NOT NULL,
    -- Who made it: the system's user, and the package and its session that acted for them, if any.
    user_id    INTEGER NOT NULL,
    username   TEXT NOT NULL,
    package    TEXT,
    session_id INTEGER,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    -- The last autosave merged into it.
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (page_id, number)
);

-- Images and files in pages. Never deleted: older versions may show them.
CREATE TABLE files (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    filename     TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size         INTEGER NOT NULL,
    uploaded_by  TEXT NOT NULL,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
