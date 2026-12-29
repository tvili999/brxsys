-- Whether the voice panel reads its answers to the user aloud: only once they turned it on.
ALTER TABLE voice_preferences ADD COLUMN speak INTEGER NOT NULL DEFAULT 0;

-- What reads them, for each language (`hu`, `en`) in which it isn't the browser's own voice: a voice
-- of a text-to-speech provider (see `tts.rs`).
CREATE TABLE voice_choices (
    user_id INTEGER NOT NULL,
    language TEXT NOT NULL,
    provider TEXT NOT NULL,
    voice TEXT NOT NULL,
    PRIMARY KEY (user_id, language)
);
