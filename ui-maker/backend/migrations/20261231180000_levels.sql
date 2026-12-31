-- How capable a model a UI was asked for, and which level's model wrote a design. Until now there was
-- only the fast one.
ALTER TABLE uis ADD COLUMN level TEXT NOT NULL DEFAULT 'fast' CHECK (level IN ('fast', 'capable'));
ALTER TABLE designs ADD COLUMN level TEXT NOT NULL DEFAULT 'fast' CHECK (level IN ('fast', 'capable'));
