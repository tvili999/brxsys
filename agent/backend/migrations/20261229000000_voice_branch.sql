-- Whom each user talks with in the voice panel: a separate model (`model`), or the session itself in a
-- branch of it (`session`), and at which effort that answers.
ALTER TABLE voice_preferences ADD COLUMN talk_with TEXT NOT NULL DEFAULT 'model';
ALTER TABLE voice_preferences ADD COLUMN session_effort TEXT NOT NULL DEFAULT 'low';
