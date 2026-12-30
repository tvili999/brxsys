CREATE TABLE favorites (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    address TEXT NOT NULL,
    name TEXT NOT NULL,
    group_name TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    UNIQUE (user_id, address)
);
