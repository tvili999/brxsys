import { Banner, Button, IconButton, cx } from '@brxsys/ui-kit'
import { ArrowLeft, Bug, Check, ChevronDown, ChevronRight, Mic, MicOff, Send, Volume2, VolumeX, X } from '@brxsys/ui-kit/icons'
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react'
import { api, type ModelChoice, type Provider, type VoicePurpose, type VoiceTopic } from '../api'
import { VoiceConversation, type Sent } from './conversation'
import { Debug } from './Debug'
import { knowsAll } from './provider'
import type { Language, Problem } from './recognition'
import { LANGUAGE_NAMES } from './sentences'
import { agendaLabel, splitReply } from './state'
import './voice.css'

const LANGUAGES: readonly { code: Language; short: string; name: string }[] = [
  { code: 'hu', short: 'HU', name: LANGUAGE_NAMES.hu },
  { code: 'en', short: 'EN', name: LANGUAGE_NAMES.en },
]

const PROBLEMS: Record<Problem, string> = {
  refused: 'The microphone isn’t allowed here. Allow it for this site in the browser, then try again.',
  'no-microphone': 'No microphone was found. Connect one, then try again.',
  network: 'The browser can’t reach its speech recognition service. Check your connection, then try again.',
  'no-service': 'This browser’s speech recognition doesn’t work here. Try Chrome, Edge or Safari.',
  language: 'This browser’s speech recognition doesn’t know this language.',
  insecure: 'The browser gives the microphone only to pages opened over HTTPS.',
  lost: 'The connection was lost. What you said last may be missing. Try again.',
  provider: 'The speech-to-text model chosen in the settings doesn’t work now.',
  setting: 'Couldn’t read which speech recognition the settings choose.',
}

/** Which calls failed, as the banner's title says it. */
function failedTitle(failed: VoicePurpose[], unsent: boolean) {
  if (unsent) return 'Not sent, as the draft wasn’t updated'
  if (failed.length > 1) return 'No answer, and the draft wasn’t updated'
  return failed[0] === 'reply' ? 'No answer' : 'The draft wasn’t updated'
}

/** Whether the debug view is open, on this browser. */
const DEBUG_KEY = 'agent.voice-debug'

function readDebugOpen(): boolean {
  try {
    return localStorage.getItem(DEBUG_KEY) === 'open'
  } catch {
    return false
  }
}

function writeDebugOpen(open: boolean) {
  try {
    if (open) localStorage.setItem(DEBUG_KEY, 'open')
    else localStorage.removeItem(DEBUG_KEY)
  } catch {
    // Only remembered for this visit.
  }
}

/** Whether a key silences the spoken answer: Space or Escape, unless it's for a field, a dialog or a menu,
 * or for a button that was reached with the keyboard. */
function isInterrupting({ key, target, ctrlKey, altKey, metaKey, shiftKey }: KeyboardEvent) {
  if ((key !== ' ' && key !== 'Escape') || ctrlKey || altKey || metaKey || shiftKey) return false
  if (!(target instanceof Element)) return true
  if (target.closest('input, textarea, select, [contenteditable], dialog, [role="dialog"], [role="menu"]')) return false
  return key === 'Escape' || !target.matches('button:focus-visible, a:focus-visible, summary:focus-visible')
}

/** How far the pointer may move in a tap, in px. */
const TAP_PX = 8

/** Whether text is selected, such as by the click that just ended. */
const hasSelection = () => window.getSelection()?.isCollapsed === false

/** The language to listen for until the user chose one: the browser's, if it's Hungarian. */
const browserLanguage = (): Language => (/^hu\b/i.test(navigator.language) ? 'hu' : 'en')

/**
 * The voice panel beside a session's conversation (over it on narrow frames): it listens while
 * it's open, a fast model answers what the user says and keeps a draft of a prompt, and Send sends
 * that to the session. Another session's needs a key of its own. Its debug view goes below it and the
 * conversation (see voice.css), so the two are siblings.
 */
export function VoicePanel({
  session,
  model,
  providers,
  onSent,
  onClose,
}: {
  session: number
  /** What the draft is sent with: the session's model, as the page shows it. */
  model: ModelChoice
  /** Those that can answer now, for the names of their models. */
  providers: Provider[]
  onSent: (sent: Sent) => void
  onClose: () => void
}) {
  const [conversation] = useState(() => new VoiceConversation(session, model))
  useEffect(() => {
    conversation.open()
    return () => void conversation.close()
  }, [conversation])

  const panel = useRef<HTMLElement>(null)
  useEffect(() => {
    panel.current?.focus({ preventScroll: true })
  }, [])

  const [debugOpen, setDebugOpen] = useState(readDebugOpen)
  const showDebug = (open: boolean) => {
    setDebugOpen(open)
    writeDebugOpen(open)
  }

  return (
    <>
      <aside ref={panel} className="chat-panel voice-panel" aria-label="Voice" tabIndex={-1}>
        <Talk
          conversation={conversation}
          model={model}
          debugOpen={debugOpen}
          onDebug={showDebug}
          onSent={onSent}
          onClose={onClose}
        />
      </aside>
      {debugOpen && (
        <Debug
          session={session}
          conversation={conversation}
          providers={providers}
          onClose={() => {
            showDebug(false)
            panel.current?.focus({ preventScroll: true })
          }}
        />
      )}
    </>
  )
}

function Talk({
  conversation,
  model,
  debugOpen,
  onDebug,
  onSent,
  onClose,
}: {
  conversation: VoiceConversation
  model: ModelChoice
  debugOpen: boolean
  onDebug: (open: boolean) => void
  onSent: (sent: Sent) => void
  onClose: () => void
}) {
  const view = useSyncExternalStore(conversation.subscribe, conversation.getView)
  const { state, listening, problem, problemMessage, recognizer, pending, interim, unsent, edit, sending, error, offline, ready, skew } = view
  const { speak, speaking, paused, canTalk, speechProblem } = view
  useEffect(() => conversation.sendWith(model, onSent))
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
        // Unless they clicked it meanwhile.
        if (conversation.getView().speak === undefined) conversation.setSpeak(preferences.speak)
      },
      () => current && setLanguage((chosen) => chosen ?? browserLanguage()),
    )
    return () => {
      current = false
    }
  }, [conversation])
  useEffect(() => {
    if (language) conversation.listen(language)
  }, [conversation, language])

  useEffect(() => {
    if (!speaking) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isInterrupting(event)) return
      // Nor does it scroll the page, or close the panel.
      event.preventDefault()
      event.stopPropagation()
      conversation.interrupt()
    }
    window.addEventListener('keydown', onKeyDown, { capture: true })
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true })
  }, [conversation, speaking])

  const choose = (code: Language) => {
    setLanguage(code)
    api.voice.prefer({ language: code }).catch(() => {})
  }
  const toggleSpeak = () => {
    conversation.setSpeak(!speak)
    api.voice.prefer({ speak: !speak }).catch(() => {})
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

  const pressed = useRef({ x: 0, y: 0 })

  const heard = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    if (heard.current) heard.current.scrollTop = heard.current.scrollHeight
  }, [state.heard, unsent, interim])

  return (
    <>
      <header className="chat-panel-header voice-header">
        <IconButton className="chat-panel-back" label="Back" variant="ghost" icon={<ArrowLeft />} onClick={onClose} />
        <h2 className="voice-title">Voice</h2>
        {/* Not before it's known, as it would come and go. */}
        {recognizer !== undefined && !knowsAll(recognizer?.ready?.languages ?? []) && (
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
        )}
        <IconButton
          className={cx(speak && 'voice-toggle--on')}
          label="Read answers aloud"
          variant="ghost"
          icon={speak ? <Volume2 /> : <VolumeX />}
          aria-pressed={speak ?? false}
          onClick={toggleSpeak}
        />
        <IconButton
          className={cx(debugOpen && 'voice-toggle--on')}
          label="Debug view"
          variant="ghost"
          icon={<Bug />}
          aria-pressed={debugOpen}
          onClick={() => onDebug(!debugOpen)}
        />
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

        {state.agenda.length > 0 && <Agenda topics={state.agenda} />}
        {/* For the keyboard, there's the button in the footer. */}
        <div
          className={cx('voice-reply', speaking && 'voice-reply--speaking')}
          aria-live="polite"
          onPointerDown={({ clientX, clientY }) => (pressed.current = { x: clientX, y: clientY })}
          onClick={({ clientX, clientY }) => {
            const { x, y } = pressed.current
            // Selecting text ends with a click too, and loses the selection when more of it comes.
            const moved = Math.hypot(clientX - x, clientY - y) > TAP_PX
            if (speaking && !moved && !hasSelection()) conversation.interrupt()
          }}
        >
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
            title={failedTitle(failed, state.unsentError !== null)}
            actions={
              <Button size="sm" onClick={() => conversation.retry()}>
                Try again
              </Button>
            }
          >
            {[...new Set(failed.map((purpose) => state.errors[purpose]?.message))].join(' ')}
          </Banner>
        )}
        {state.unsentError && failed.length === 0 && (
          <Banner className="voice-banner" title="Not sent">
            {state.unsentError}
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
          {/* While it speaks, that may be its own voice. */}
          {pending && !interim && (!speaking || paused) && (
            <p className="voice-interim" aria-label="Speech is being recognized">
              …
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
            {problem === 'provider' && problemMessage ? problemMessage : PROBLEMS[problem]}
            {problem === 'setting' && problemMessage && ` ${problemMessage}`}
          </Banner>
        )}
        {speechProblem && (
          <Banner className="voice-banner" title="Not read aloud">
            {speechProblem}
          </Banner>
        )}
        {!noticeSeen && recognizer === null && (
          <p className="voice-note">
            Your browser recognizes the speech. The audio usually goes to its vendor, such as Google, Microsoft or
            Apple.
            <Button size="sm" variant="ghost" onClick={closeNotice}>
              OK
            </Button>
          </p>
        )}
        {state.action ? (
          <div className="voice-actions">
            <Sending key={state.action.id} sendsAt={state.action.sendsAt} skew={skew} />
            <Button className="voice-send" onClick={() => conversation.cancelAction()}>
              Cancel
            </Button>
          </div>
        ) : (
          <div className="voice-actions">
            <Listening
              listening={listening}
              stopped={problem !== null}
              speaking={speaking}
              paused={paused}
              canTalk={canTalk}
              onInterrupt={() => conversation.interrupt()}
              onListen={() => language && conversation.listen(language)}
            />
            <Button
              variant="primary"
              className="voice-send"
              loading={sending}
              disabled={sending || !draft.trim() || (rewriting !== undefined && edit === null)}
              onClick={() => conversation.send()}
            >
              Send
            </Button>
          </div>
        )}
      </footer>
    </>
  )
}

const TOPIC_STATES: Record<VoiceTopic['state'], string> = { now: 'now', next: 'to come', done: 'done' }

/** The topic that's on; a click shows them all. */
function Agenda({ topics }: { topics: readonly VoiceTopic[] }) {
  const [open, setOpen] = useState(false)
  return (
    <div className="voice-agenda">
      <button type="button" className="voice-agenda-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span dir="auto">{agendaLabel(topics)}</span>
        {open ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
      </button>
      {open && (
        <ol aria-label="Topics">
          {topics.map(({ state, text }, index) => (
            <li key={index} className={`voice-topic--${state}`} aria-current={state === 'now' || undefined}>
              <span className="voice-topic-mark">{state === 'done' ? <Check aria-hidden /> : null}</span>
              <span dir="auto">{text}</span>
              <span className="bx-visually-hidden">, {TOPIC_STATES[state]}</span>
            </li>
          ))}
        </ol>
      )}
    </div>
  )
}

/** That the draft is about to be sent, as the user said, and in how long. */
function Sending({ sendsAt, skew }: { sendsAt: number | null; skew: number }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 100)
    return () => window.clearInterval(timer)
  }, [])
  const left = sendsAt === null ? null : Math.ceil((sendsAt - now - skew) / 1000)
  const inSeconds = (count: number) => `Sending in ${count} ${count === 1 ? 'second' : 'seconds'}`
  return (
    <div className="voice-listening voice-listening--on">
      <Send aria-hidden />
      <span aria-hidden>
        {left === null ? 'Sending once the draft is ready' : left > 0 ? inSeconds(Math.min(left, 3)) : 'Sending…'}
      </span>
      {/* Not every second. */}
      <span className="bx-visually-hidden" role="status">
        {left === null ? 'Sending once the draft is ready' : inSeconds(3)}
      </span>
    </div>
  )
}

/** Whether it hears the user; once it stopped, a button to go on. */
function Listening({
  listening,
  stopped,
  speaking,
  paused,
  canTalk,
  onInterrupt,
  onListen,
}: {
  listening: boolean
  stopped: boolean
  /** It reads an answer. */
  speaking: boolean
  /** It paused that, to hear whether the user talks. */
  paused: boolean
  /** It hears them talk over it. */
  canTalk: boolean
  onInterrupt: () => void
  onListen: () => void
}) {
  if (speaking) {
    return (
      <button type="button" className="voice-listening voice-listening--button" onClick={onInterrupt}>
        {paused ? <Mic aria-hidden /> : <Volume2 aria-hidden />}
        <span>{paused ? 'Paused, listening' : canTalk ? 'Talk or tap to interrupt' : 'Tap to interrupt'}</span>
      </button>
    )
  }
  if (stopped) {
    return (
      <button type="button" className="voice-listening voice-listening--button" onClick={onListen}>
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
