-- The model the user chose for a level. A level without one uses the default.
CREATE TABLE level_models (
    level TEXT PRIMARY KEY CHECK (level IN ('fast', 'capable')),
    -- The package that offers it, and its id and name there.
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    name TEXT NOT NULL,
    -- NULL is the model's own default.
    effort TEXT
);
