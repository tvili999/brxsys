CREATE TABLE folders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id INTEGER REFERENCES folders (id),
    name TEXT NOT NULL
);

CREATE INDEX folders_parent_id ON folders (parent_id);

ALTER TABLE entries ADD COLUMN folder_id INTEGER REFERENCES folders (id);

CREATE INDEX entries_folder_id ON entries (folder_id);
