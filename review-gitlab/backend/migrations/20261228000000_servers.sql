-- The GitLab servers, which everyone shares. Ids aren't used again, as addresses of the connect
-- page have them.
CREATE TABLE servers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    -- With a slash at its end, e.g. `https://gitlab.example.com/`.
    address TEXT NOT NULL UNIQUE
);

-- Each user's own account at a server.
CREATE TABLE accounts (
    server_id INTEGER NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL,
    -- The address the token was connected for, and the only one it's ever sent to.
    address TEXT NOT NULL,
    -- Sealed, and bound to the three above.
    token BLOB NOT NULL,
    username TEXT NOT NULL,
    name TEXT NOT NULL,
    -- The day, e.g. `2027-03-01`, if it's known.
    expires_at TEXT,
    PRIMARY KEY (server_id, user_id)
);
