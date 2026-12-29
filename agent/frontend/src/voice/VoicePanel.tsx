import { Banner, Button, IconButton, cx } from '@brxsys/ui-kit'
import { ArrowLeft, Mic, MicOff, X } from '@brxsys/ui-kit/icons'
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { api, type ModelChoice, type VoicePurpose } from '../api'
import { VoiceConversation, type Sent } from './conversation'
import type { Language, Problem } from './recognition'
import { splitReply } from './state'
import './voice.css'

const LANGUAGES: readonly { code: Language; short: string; name: string }[] = [
  { code: 'hu', short: 'HU', name: 'Hungarian' },
  { code: 'en', short: 'EN', name: 'English' },
]

const PROBLEMS: Record<Problem, string> = {
  refused: 'The microphone isn’t allowed here. Allow it for this site in the browser, then try again.',
  'no-microphone': 'No microphone was found. Connect one, then try again.',
  network: 'The browser can’t reach its speech recognition service. Check your connection, then try again.',
  'no-service': 'This browser’s speech recognition doesn’t work here. Try Chrome, Edge or Safari.',
  language: 'This browser’s speech recognition doesn’t know this language.',
}

/** Which calls failed, as the banner's title says it. */
function failedTitle(failed: VoicePurpose[]) {
  if (failed.length > 1) return 'No answer, and the draft wasn’t updated'
  return failed[0] === 'reply' ? 'No answer' : 'The draft wasn’t updated'
}

/** The language to listen for until the user chose one: the browser's, if it's Hungarian. */
const browserLanguage = (): Language => (/^hu\b/i.test(navigator.language) ? 'hu' : 'en')

/**
 * The voice panel beside a session's conversation (over it on narrow frames): it listens while
 * it's open, a fast model answers what the user says and keeps a draft of a prompt, and Send sends
 * that to the session. Another session's needs a key of its own.
 */
export function VoicePanel({
  session,
  model,
  onSent,
  onClose,
}: {
  session: number
  /** What the draft is sent with: the session's model, as the page shows it. */
  model: ModelChoice
  onSent: (sent: Sent) => void
  onClose: () => void
}) {
  const [conversation] = useState(() => new VoiceConversation(session))
  useEffect(() => {
    conversation.open()
    return () => void conversation.close()
  }, [conversation])

  const panel = useRef<HTMLElement>(null)
  useEffect(() => {
    panel.current?.focus({ preventScroll: true })
  }, [])

  return (
    <aside ref={panel} className="chat-panel voice-panel" aria-label="Voice" tabIndex={-1}>
      <Talk conversation={conversation} model={model} onSent={onSent} onClose={onClose} />
    </aside>
  )
}

function Talk({
  conversation,
  model,
  onSent,
  onClose,
}: {
  conversation: VoiceConversation
  model: ModelChoice
  onSent: (sent: Sent) => void
  onClose: () => void
}) {
  const view = useSyncExternalStore(conversation.subscribe, conversation.getView)
  const { state, listening, problem, interim, unsent, edit, sending, error, offline, ready } = view
  /** Null until it's known: listening starts then. */
  const [language, setLanguage] = useState<Language | null>(null)
  const [noticeSeen, setNoticeSeen] = useState(true)
  useEffect(() => {
    let current = true
    api.voice.preferences().then(
      (preferences) => {
        if (!current) return
        setLanguage((chosen) => chosen ?? preferences.language ?? browserLanguage())
        setNoticeSeen(preferences.audio_notice_seen)
      },
      () => current && setLanguage((chosen) => chosen ?? browserLanguage()),
    )
    return () => {
      current = false
    }
  }, [])
  useEffect(() => {
    if (language) conversation.listen(language)
  }, [conversation, language])

  const choose = (code: Language) => {
    setLanguage(code)
    api.voice.prefer({ language: code }).catch(() => {})
  }
  const closeNotice = () => {
    setNoticeSeen(true)
    api.voice.prefer({ audio_notice_seen: true }).catch(() => {})
  }

  const [editing, setEditing] = useState(false)
  const rewriting = state.calls.draft
  // The rewrite shows as it comes, unless the user is in the draft: that's the one they edit.
  const draft = edit ?? (!editing && rewriting?.text ? rewriting.text : state.draft.text)
  const reply = splitReply(state.calls.reply?.text || state.reply.text)
  const failed = (['reply', 'draft'] as const).filter((purpose) => state.errors[purpose])

  const box = useRef<HTMLTextAreaElement>(null)
  useLayoutEffect(() => {
    const element = box.current
    if (!element) return
    element.style.height = 'auto'
    element.style.height = `${element.scrollHeight + 2}px`
  }, [draft])

  const heard = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    if (heard.current) heard.current.scrollTop = heard.current.scrollHeight
  }, [state.heard, unsent, interim])

  return (
    <>
      <header className="chat-panel-header voice-header">
        <IconButton className="chat-panel-back" label="Back" variant="ghost" icon={<ArrowLeft />} onClick={onClose} />
        <h2 className="voice-title">Voice</h2>
        <div className="voice-languages" role="radiogroup" aria-label="Language you speak">
          {LANGUAGES.map(({ code, short, name }) => (
            <label key={code} className="voice-language" title={name}>
              <input
                type="radio"
                name="voice-language"
                aria-label={name}
                checked={language === code}
                onChange={() => choose(code)}
              />
              <span aria-hidden>{short}</span>
            </label>
          ))}
        </div>
        <IconButton className="chat-panel-close" label="Close" variant="ghost" icon={<X />} onClick={onClose} />
      </header>

      <div className="voice-body">
        <div className="voice-label">
          <label htmlFor="voice-draft">Draft</label>
          <span className="voice-hint" role="status">
            {rewriting ? 'Writing…' : draft ? 'Click to edit' : ''}
          </span>
        </div>
        <textarea
          ref={box}
          id="voice-draft"
          dir="auto"
          className={cx('voice-draft', rewriting && !editing && edit === null && 'voice-draft--writing')}
          rows={3}
          placeholder={ready ? 'The prompt appears here as you talk.' : ''}
          value={draft}
          readOnly={sending || !ready}
          onFocus={() => setEditing(true)}
          onBlur={() => setEditing(false)}
          onChange={(event) => conversation.edit(event.target.value)}
        />

        <div className="voice-reply" aria-live="polite">
          {reply.text && <p dir="auto">{reply.text}</p>}
          {reply.questions.length > 0 && (
            <ul>
              {reply.questions.map((question, index) => (
                <li key={index} dir="auto">{question}</li>
              ))}
            </ul>
          )}
        </div>
      </div>

      <footer className="voice-footer">
        {failed.length > 0 && (
          <Banner
            className="voice-banner"
            title={failedTitle(failed)}
            actions={
              <Button size="sm" onClick={() => conversation.retry()}>
                Try again
              </Button>
            }
          >
            {[...new Set(failed.map((purpose) => state.errors[purpose]?.message))].join(' ')}
          </Banner>
        )}
        {error && (
          <Banner className="voice-banner" title="That didn’t work">
            {error}
          </Banner>
        )}
        <h3 className="voice-label">Heard</h3>
        <div ref={heard} className="voice-heard">
          {state.heard.map(({ id, text }) => (
            <p key={id} dir="auto">{text}</p>
          ))}
          {unsent.map(({ key, text }) => (
            <p key={key} dir="auto">{text}</p>
          ))}
          {interim && (
            <p className="voice-interim" dir="auto">
              {interim}
            </p>
          )}
        </div>
        {offline && (
          <p className="voice-note" role="status">
            Reconnecting… What you say is kept.
          </p>
        )}
        {problem && (
          <Banner className="voice-banner" title="Not listening">
            {PROBLEMS[problem]}
          </Banner>
        )}
        {!noticeSeen && (
          <p className="voice-note">
            Your browser recognizes the speech. The audio usually goes to its vendor, such as Google, Microsoft or
            Apple.
            <Button size="sm" variant="ghost" onClick={closeNotice}>
              OK
            </Button>
          </p>
        )}
        <div className="voice-actions">
          <Listening
            listening={listening}
            stopped={problem !== null}
            onListen={() => language && conversation.listen(language)}
          />
          <Button
            variant="primary"
            className="voice-send"
            loading={sending}
            disabled={sending || !draft.trim() || (rewriting !== undefined && edit === null)}
            onClick={() => conversation.send(model, onSent)}
          >
            Send
          </Button>
        </div>
      </footer>
    </>
  )
}

/** Whether it hears the user; once it stopped, a button to go on. */
function Listening({ listening, stopped, onListen }: { listening: boolean; stopped: boolean; onListen: () => void }) {
  if (stopped) {
    return (
      <button type="button" className="voice-listening voice-listening--stopped" onClick={onListen}>
        <MicOff aria-hidden />
        <span>Try again</span>
      </button>
    )
  }
  return (
    <div className={cx('voice-listening', listening && 'voice-listening--on')}>
      <Mic aria-hidden />
      <span role="status">{listening ? 'Listening' : 'Starting…'}</span>
      <span className="voice-wave" aria-hidden>
        {WAVE.map((height, index) => (
          <i key={index} style={{ height, animationDelay: `${(index % 7) * -130}ms` }} />
        ))}
      </span>
    </div>
  )
}

/** The wave's bars, in px: it says that it listens, not how loud it is. */
const WAVE = Array.from({ length: 24 }, (_, i) => Math.round(3 + 14 * Math.abs(Math.sin(i * 1.7) * Math.cos(i * 0.6 + 0.4))))
