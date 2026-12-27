-- Going back to before a change is a kind of its own, and a version that moved its page keeps where
-- it was. SQLite can't change a CHECK, so the table is made anew; nothing refers to it.

CREATE TABLE new_versions (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id      INTEGER NOT NULL REFERENCES pages (id),
    -- Counts the page's saves. Autosaves merged into one version take the latest save's number, so
    -- numbers can be missing, and a save based on an earlier one of them is still seen as stale.
    number       INTEGER NOT NULL,
    kind         TEXT NOT NULL
                 CHECK (kind IN ('create', 'edit', 'rename', 'move', 'delete', 'restore', 'revert')),
    summary      TEXT NOT NULL,
    title        TEXT NOT NULL,
    content      TEXT NOT NULL,
    parent_id    INTEGER REFERENCES pages (id),
    position     INTEGER NOT NULL,
    -- The page's place among its siblings before this change, when the change moved it. The place
    -- in the version before can be another one: siblings shift a page without a version of its own.
    old_position INTEGER,
    -- Who made it: the system's user, and the package and its session that acted for them, if any.
    user_id      INTEGER NOT NULL,
    username     TEXT NOT NULL,
    package      TEXT,
    session_id   INTEGER,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    -- The last autosave merged into it.
    updated_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (page_id, number)
);

-- For the moves so far, the place in the version before is the best that's known.
INSERT INTO new_versions (id, page_id, number, kind, summary, title, content, parent_id, position,
                          old_position, user_id, username, package, session_id, created_at, updated_at)
SELECT v.id, v.page_id, v.number, v.kind, v.summary, v.title, v.content, v.parent_id, v.position,
       CASE WHEN v.kind = 'move' OR (v.kind = 'restore' AND v.parent_id IS NOT b.parent_id)
            THEN b.position END,
       v.user_id, v.username, v.package, v.session_id, v.created_at, v.updated_at
FROM versions v
LEFT JOIN versions b ON b.page_id = v.page_id
    AND b.number = (SELECT MAX(number) FROM versions WHERE page_id = v.page_id AND number < v.number);

DROP TABLE versions;
ALTER TABLE new_versions RENAME TO versions;
