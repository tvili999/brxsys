-- What search looks in: the pages split into passages, by words and with an embedding model's vectors.
-- All of it is made from the pages, by the indexer (src/search/index.rs).

-- An index is every page split to fit one model, or none (only by words). Search uses the active one;
-- the other one, if any, is being built to replace it.
CREATE TABLE search_indexes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    active     INTEGER NOT NULL UNIQUE CHECK (active IN (0, 1)),
    -- The package and its model, all of them NULL without one. What's known of the model is kept, as
    -- the package can be gone.
    provider   TEXT,
    model      TEXT,
    model_name TEXT,
    dimensions INTEGER,
    max_tokens INTEGER
);

INSERT INTO search_indexes (active) VALUES (1);

-- The pages in an index, as they were when they were split.
CREATE TABLE search_pages (
    index_id INTEGER NOT NULL REFERENCES search_indexes (id) ON DELETE CASCADE,
    page_id  INTEGER NOT NULL REFERENCES pages (id),
    version  INTEGER NOT NULL,
    title    TEXT NOT NULL,
    path     TEXT NOT NULL,
    PRIMARY KEY (index_id, page_id)
) WITHOUT ROWID;

CREATE TABLE passages (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    index_id INTEGER NOT NULL REFERENCES search_indexes (id) ON DELETE CASCADE,
    page_id  INTEGER NOT NULL REFERENCES pages (id),
    -- Its heading in the page's link; NULL for what's before the first one.
    anchor   TEXT,
    title    TEXT NOT NULL,
    -- The titles of the pages above.
    path     TEXT NOT NULL,
    -- Its heading, after those it's under, one per line.
    headings TEXT NOT NULL,
    body     TEXT NOT NULL
);

CREATE INDEX passages_page ON passages (index_id, page_id);

CREATE TABLE vectors (
    passage_id INTEGER PRIMARY KEY REFERENCES passages (id) ON DELETE CASCADE,
    index_id   INTEGER NOT NULL,
    -- The page was renamed or moved since: still good to find the passage by, but to be made again.
    stale      INTEGER NOT NULL DEFAULT 0,
    -- 32-bit floats, little-endian.
    vector     BLOB NOT NULL
);

CREATE INDEX vectors_index ON vectors (index_id);

CREATE VIRTUAL TABLE passages_fts USING fts5 (
    title, path, headings, body,
    content = 'passages', content_rowid = 'id', tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER passages_insert AFTER INSERT ON passages BEGIN
    INSERT INTO passages_fts (rowid, title, path, headings, body)
    VALUES (new.id, new.title, new.path, new.headings, new.body);
END;

CREATE TRIGGER passages_delete AFTER DELETE ON passages BEGIN
    INSERT INTO passages_fts (passages_fts, rowid, title, path, headings, body)
    VALUES ('delete', old.id, old.title, old.path, old.headings, old.body);
END;

CREATE TRIGGER passages_update AFTER UPDATE OF title, path, headings, body ON passages BEGIN
    INSERT INTO passages_fts (passages_fts, rowid, title, path, headings, body)
    VALUES ('delete', old.id, old.title, old.path, old.headings, old.body);
    INSERT INTO passages_fts (rowid, title, path, headings, body)
    VALUES (new.id, new.title, new.path, new.headings, new.body);
END;
