-- What turns the speech in the voice panel into text, for everyone: a model of a speech-to-text
-- provider (see `stt.rs`). Null for the browser's own recognizer.
ALTER TABLE settings ADD COLUMN stt_provider TEXT;
ALTER TABLE settings ADD COLUMN stt_model TEXT;
