-- The sounds each user chose for the chat (see `sounds.rs`): a sound set by its id, none for the
-- default, and their own files for the set `custom`, one per event.
CREATE TABLE sound_choices (
    user_id INTEGER PRIMARY KEY,
    sound_set TEXT NOT NULL
);

-- AUTOINCREMENT, so a replaced file gets an id never used before: pages keep a file by its id.
CREATE TABLE custom_sounds (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    -- `done` or `approval`.
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    data BLOB NOT NULL,
    UNIQUE (user_id, kind)
);
