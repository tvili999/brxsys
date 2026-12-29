-- The voice conversation beside a session (see `voice.rs`): everything that happened in it, in
-- order. The session's own model never sees it. AUTOINCREMENT, so a page that has the events up to
-- an id never takes a new one for one it knows.
CREATE TABLE voice_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    -- heard, turn_ended, call_started, first_text, call_finished, call_cancelled, call_failed,
    -- edited or sent.
    kind TEXT NOT NULL,
    -- What belongs to its kind, a JSON object.
    data TEXT NOT NULL,
    -- For what a call did after it started: its `call_started`.
    call_id INTEGER,
    -- For a `heard` phrase: the page's own id for it, so one sent twice is kept once.
    key TEXT,
    -- For a `call_started`: what the model was sent, JSON.
    request TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (session_id, key)
);
CREATE INDEX voice_events_session ON voice_events (session_id, id);
CREATE INDEX voice_events_call ON voice_events (call_id);

-- What each user chose in the voice panel: the language they speak (`hu` or `en`; null until
-- they choose), and whether they were told where the audio goes.
CREATE TABLE voice_preferences (
    user_id INTEGER PRIMARY KEY,
    language TEXT,
    audio_notice_seen INTEGER NOT NULL DEFAULT 0
);

-- The model of the voice panel, for everyone. Null for the small model of the session's provider.
-- The effort may be null with a model, meaning the model's default.
ALTER TABLE settings ADD COLUMN voice_provider TEXT;
ALTER TABLE settings ADD COLUMN voice_model TEXT;
ALTER TABLE settings ADD COLUMN voice_effort TEXT;
