-- The design that the user said something is wrong with, which this one was written to replace: what
-- going back shows. A correction of a fix that broke has the same one as that fix.
ALTER TABLE designs ADD COLUMN before_id INTEGER REFERENCES designs (id);

-- The user asked for a fix, which is being written. The UI stays as it is until that's there. When it
-- fails, `error` says why, also in a UI that's ready.
ALTER TABLE uis ADD COLUMN fixing INTEGER NOT NULL DEFAULT 0;

CREATE INDEX uis_design ON uis (design_id);
