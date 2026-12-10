-- Model routes (see `routes.rs`): a named, ordered list of provider models. A session picks a route
-- like a model, and its runs go to the first entry until that one's usage limit is reached and the
-- user chooses to go on with the next. `entries` is a JSON array of `{provider, model}`.
CREATE TABLE routes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE,
    entries TEXT NOT NULL
);
