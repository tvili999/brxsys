-- The user answered it, so it stays as it is: a fix or going back in another UI leaves it out.
ALTER TABLE uis ADD COLUMN answered INTEGER NOT NULL DEFAULT 0;
