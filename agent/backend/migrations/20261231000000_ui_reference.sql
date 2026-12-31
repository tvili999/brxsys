-- What the UI's package knows it by, given back when it was told of the UI; NULL when it gave none.
ALTER TABLE uis ADD COLUMN reference TEXT;
