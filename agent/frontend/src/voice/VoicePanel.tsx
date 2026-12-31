import { Banner, Button, IconButton, Modal, Toggle, cx } from '@brxsys/ui-kit'
import {
  Bug,
  Check,
  ChevronDown,
  ChevronRight,
  Ellipsis,
  FileText,
  Mic,
  MicOff,
  Send,
  Users,
  Volume2,
  VolumeX,
  X,
} from '@brxsys/ui-kit/icons'
import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type RefObject,
} from 'react'
import { api, type ModelChoice, type Provider, type VoicePurpose, type VoiceTopic } from '../api'
import { VoiceConversation, type Sent } from './conversation'
import { Debug } from './Debug'
import { Grip } from './Grip'
import { useKeyboard } from './keyboard'
import { knowsAll } from './provider'
import type { Language, Problem } from './recognition'
import { LANGUAGE_NAMES } from './sentences'
import { CSS_HEIGHTS, useLayout, useSheet } from './sheet'
import { agendaLabel, splitReply } from './state'
import { Thread } from './Thread'
import { threadOf } from './threadItems'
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
 * or for a button (or the sheet's handle) that was reached with the keyboard. */
function isInterrupting({ key, target, ctrlKey, altKey, metaKey, shiftKey }: KeyboardEvent) {
  if ((key !== ' ' && key !== 'Escape') || ctrlKey || altKey || metaKey || shiftKey) return false
  if (!(target instanceof Element)) return true
  if (target.closest('input, textarea, select, [contenteditable], dialog, [role="dialog"], [role="menu"]')) return false
  return key === 'Escape' || !target.matches(':is(button, a, summary, [role="slider"]):focus-visible')
}

/** The language to listen for until the user chose one: the browser's, if it's Hungarian. */
const browserLanguage = (): Language => (/^hu\b/i.test(navigator.language) ? 'hu' : 'en')

/**
 * The voice panel beside a session's conversation (a sheet below it on narrow frames, see `sheet.ts`):
 * it listens while it's open, a fast model answers what the user says and keeps a draft of a prompt,
 * and Send sends that to the session. Another session's needs a key of its own. Its debug view goes
 * below it and the conversation (see voice.css), so the two are siblings.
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
      <Talk
        panel={panel}
        conversation={conversation}
        model={model}
        debugOpen={debugOpen}
        onDebug={showDebug}
        onSent={onSent}
        onClose={onClose}
      />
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
  panel,
  conversation,
  model,
  debugOpen,
  onDebug,
  onSent,
  onClose,
}: {
  panel: RefObject<HTMLElement | null>
  conversation: VoiceConversation
  model: ModelChoice
  debugOpen: boolean
  onDebug: (open: boolean) => void
  onSent: (sent: Sent) => void
  onClose: () => void
}) {
  const view = useSyncExternalStore(conversation.subscribe, conversation.getView)
  const { state, listening, problem, problemMessage, recognizer, edit, sending, error, offline, ready, skew } = view
  const { speak, speaking, paused, canTalk, speechProblem, events, older } = view
  const { oneVoice, ownVoice, everyone, ignoring } = view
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
        conversation.setOwnVoice(preferences.own_voice)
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

  const layout = useLayout()
  const sheet = useSheet(panel, layout === 'sheet')
  const isBar = sheet.shown === 'bar'

  const [editing, setEditing] = useState(false)
  const [draftOpen, setDraftOpen] = useState(false)
  /** On a narrow frame the draft is over the thread, once it's opened. */
  const draftShown = layout === 'wide' || (draftOpen && !isBar)
  const typing = editing && draftShown
  const keyboard = useKeyboard(panel, typing && layout !== 'wide')
  const rewriting = state.calls.draft
  // The rewrite shows as it comes, unless the user is in the draft: that's the one they edit.
  const draft = edit ?? (!typing && rewriting?.text ? rewriting.text : state.draft.text)
  const failed = (['reply', 'draft'] as const).filter((purpose) => state.errors[purpose])

  const closeDraft = () => {
    setDraftOpen(false)
    setEditing(false)
  }

  /** The draft as the user saw it last, without a rewrite that isn't done. */
  const [seen, setSeen] = useState('')
  const stored = edit ?? state.draft.text
  if (draftShown && seen !== stored) setSeen(stored)
  const isNews = stored.trim() !== '' && seen !== stored

  // About to be sent by voice, it shows by itself: that's the last chance to read it.
  const action = state.action?.id ?? null
  const [lastAction, setLastAction] = useState<number | null>(null)
  if (action !== lastAction) {
    setLastAction(action)
    if (action !== null) {
      setDraftOpen(true)
      sheet.raise()
    }
  }
  // Once it's sent there's nothing more to see in it.
  const sent = events.findLast(({ kind }) => kind === 'sent')?.id
  const [lastSent, setLastSent] = useState(sent)
  if (sent !== lastSent) {
    setLastSent(sent)
    closeDraft()
  }

  const box = useRef<HTMLTextAreaElement>(null)
  useLayoutEffect(() => {
    const element = box.current
    const around = element?.parentElement
    if (!element || !around) return
    // On a narrow frame it has all the room there is.
    if (layout !== 'wide') {
      element.style.height = ''
      return
    }
    // Measured without making room for the thread meanwhile, which would lose its place.
    around.style.height = `${around.offsetHeight}px`
    element.style.height = 'auto'
    const { scrollHeight } = element
    element.style.height = `${scrollHeight + 2}px`
    around.style.height = ''
  }, [draft, layout])
  useLayoutEffect(() => {
    if (!draftShown) box.current?.blur()
  }, [draftShown])

  const items = useMemo(() => {
    const before = older.events.filter(({ id }) => id < (events.at(0)?.id ?? 0))
    return threadOf([...before, ...events])
  }, [older.events, events])

  const [agendaOpen, setAgendaOpen] = useState(false)
  const agendaId = useId()
  const [menuOpen, setMenuOpen] = useState(false)
  const chooser =
    // Not before it's known, as it would come and go.
    recognizer !== undefined && !knowsAll(recognizer?.ready?.languages ?? []) ? (
      <Languages language={language} onChoose={choose} />
    ) : null
  /** It could listen to the user alone. */
  const canChooseWhom = ownVoice && recognizer?.ready?.one_voice === true
  /** It doesn't listen to whom it's to yet. */
  const switching = canChooseWhom && everyone === oneVoice
  const agenda = state.agenda.length > 0 && (
    <AgendaToggle topics={state.agenda} open={agendaOpen} list={agendaId} onToggle={() => setAgendaOpen(!agendaOpen)} />
  )
  const topics = agenda && agendaOpen && <Topics id={agendaId} topics={state.agenda} />

  const answered = items.findLast((item) => item.kind === 'answer')
  const answer = splitReply(state.calls.reply?.text || answered?.text || '')
  const trouble = problem
    ? 'Not listening'
    : failed.length > 0
      ? failedTitle(failed, state.unsentError !== null)
      : offline
        ? 'Reconnecting…'
        : null
  const status = (
    <Listening
      listening={listening && !switching}
      stopped={problem !== null}
      speaking={speaking}
      paused={paused}
      canTalk={canTalk}
      oneVoice={oneVoice}
      ignoring={ignoring && oneVoice}
      onInterrupt={() => conversation.interrupt()}
      onListen={() => language && conversation.listen(language)}
    />
  )
  const height = typing ? '100%' : sheet.dragged === null ? CSS_HEIGHTS[sheet.height] : `${sheet.dragged}px`

  return (
    <aside
      ref={panel}
      className={cx(
        'chat-panel voice-panel',
        `voice-panel--${layout}`,
        isBar && 'voice-panel--bar',
        sheet.dragged !== null && 'voice-panel--dragged',
        // Hardly more than the draft and its buttons fits above the keyboard.
        keyboard.left < TIGHT_PX && 'voice-panel--tight',
      )}
      style={
        layout === 'wide'
          ? undefined
          : ({ '--voice-height': height, '--voice-hidden': `${keyboard.hidden}px` } as CSSProperties)
      }
      aria-label="Voice"
      tabIndex={-1}
      {...(typing ? {} : sheet.handlers)}
      onKeyDown={(event) => {
        // Escape closes the draft before the panel.
        if (event.key !== 'Escape' || event.defaultPrevented || layout === 'wide' || !draftShown) return
        if (event.target instanceof Element && event.target.closest('dialog')) return
        event.preventDefault()
        closeDraft()
      }}
    >
      <div
        className="voice-grip"
        // The buttons work without taking the focus from the draft: the sheet would move under the pointer.
        onMouseDown={(event) => typing && layout !== 'wide' && event.preventDefault()}
      >
        {layout === 'sheet' && <Grip height={sheet.height} onChange={sheet.setHeight} />}
        <header className="chat-panel-header voice-header">
          {layout !== 'wide' && agenda ? agenda : <h2 className="voice-title">Voice</h2>}
          {layout === 'wide' ? (
            chooser
          ) : (
            <button
              type="button"
              className={cx('voice-draft-button', draftOpen && 'voice-toggle--on')}
              aria-expanded={draftOpen}
              onClick={() => (draftOpen ? closeDraft() : setDraftOpen(true))}
            >
              <FileText aria-hidden />
              Draft
              {isNews && (
                <span className="voice-news">
                  <span className="bx-visually-hidden">, changed</span>
                </span>
              )}
            </button>
          )}
          {layout === 'wide' && canChooseWhom && (
            <IconButton
              className={cx(everyone && 'voice-toggle--on')}
              label="Listen to everyone"
              variant="ghost"
              icon={<Users />}
              aria-pressed={everyone}
              onClick={() => conversation.hearEveryone(!everyone)}
            />
          )}
          <IconButton
            className={cx(speak && 'voice-toggle--on')}
            label="Read answers aloud"
            variant="ghost"
            icon={speak ? <Volume2 /> : <VolumeX />}
            aria-pressed={speak ?? false}
            onClick={toggleSpeak}
          />
          {layout === 'wide' ? (
            <IconButton
              className={cx(debugOpen && 'voice-toggle--on')}
              label="Debug view"
              variant="ghost"
              icon={<Bug />}
              aria-pressed={debugOpen}
              onClick={() => onDebug(!debugOpen)}
            />
          ) : (
            <IconButton label="More" variant="ghost" icon={<Ellipsis />} onClick={() => setMenuOpen(true)} />
          )}
          <IconButton label="Close" variant="ghost" icon={<X />} onClick={onClose} />
        </header>
      </div>

      {isBar && (
        <div className="voice-mini voice-grip">
          {status}
          <button type="button" className="voice-mini-text" onClick={() => sheet.setHeight('half')}>
            <span dir="auto">{trouble ?? ([answer.text, ...answer.questions].filter(Boolean).join('\n') || 'Voice')}</span>
          </button>
        </div>
      )}

      <div className="voice-body">
        {layout !== 'wide' && topics}
        <div className="voice-talk">
          <section className="voice-draft-box" hidden={!draftShown}>
            <div className="voice-label">
              <label htmlFor="voice-draft">Draft</label>
              <span className="voice-hint" role="status">
                {rewriting ? 'Writing…' : draft ? (layout === 'wide' ? 'Click to edit' : 'Tap to edit') : ''}
              </span>
            </div>
            <textarea
              ref={box}
              id="voice-draft"
              dir="auto"
              className={cx('voice-draft', rewriting && !typing && edit === null && 'voice-draft--writing')}
              rows={3}
              placeholder={ready ? 'The prompt appears here as you talk.' : ''}
              value={draft}
              readOnly={sending || !ready}
              onFocus={() => setEditing(true)}
              onBlur={() => setEditing(false)}
              onChange={(event) => conversation.edit(event.target.value)}
            />
          </section>
          {layout === 'wide' && agenda}
          {layout === 'wide' && topics}
          <Thread conversation={conversation} view={view} items={items} covered={layout !== 'wide' && draftShown} />
        </div>
      </div>

      <footer className="voice-footer">
        <div className="voice-notes">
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
        </div>
        {state.action ? (
          <div className="voice-actions">
            <Sending key={state.action.id} sendsAt={state.action.sendsAt} skew={skew} />
            <Button className="voice-send" onClick={() => conversation.cancelAction()}>
              Cancel
            </Button>
          </div>
        ) : (
          <div className="voice-actions">
            {status}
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

      <Modal
        open={menuOpen}
        onClose={() => setMenuOpen(false)}
        title="Voice"
        actions={<Button onClick={() => setMenuOpen(false)}>Close</Button>}
      >
        <div className="voice-menu">
          {menuOpen && chooser && (
            <div className="voice-menu-row">
              Language you speak
              {chooser}
            </div>
          )}
          {canChooseWhom && (
            <div className="voice-menu-row">
              Listen to everyone
              <Toggle
                aria-label="Listen to everyone"
                checked={everyone}
                onChange={(event) => conversation.hearEveryone(event.target.checked)}
              />
            </div>
          )}
          <button
            type="button"
            className="tree-menu-option"
            onClick={() => {
              setMenuOpen(false)
              onDebug(true)
            }}
          >
            <Bug aria-hidden />
            Debug view
          </button>
        </div>
      </Modal>
    </aside>
  )
}

/** Less room than this above the on-screen keyboard goes to the draft and its buttons alone, in px. */
const TIGHT_PX = 240

function Languages({ language, onChoose }: { language: Language | null; onChoose: (code: Language) => void }) {
  return (
    <div className="voice-languages" role="radiogroup" aria-label="Language you speak">
      {LANGUAGES.map(({ code, short, name }) => (
        <label key={code} className="voice-language" title={name}>
          <input
            type="radio"
            name="voice-language"
            aria-label={name}
            checked={language === code}
            onChange={() => onChoose(code)}
          />
          <span aria-hidden>{short}</span>
        </label>
      ))}
    </div>
  )
}

const TOPIC_STATES: Record<VoiceTopic['state'], string> = { now: 'now', next: 'to come', done: 'done' }

/** The topic that's on; a click shows them all. */
function AgendaToggle({
  topics,
  open,
  list,
  onToggle,
}: {
  topics: readonly VoiceTopic[]
  open: boolean
  /** The id of the `Topics`. */
  list: string
  onToggle: () => void
}) {
  const { topic, place } = agendaLabel(topics)
  return (
    <button type="button" className="voice-agenda-toggle" aria-expanded={open} aria-controls={list} onClick={onToggle}>
      <span className="voice-agenda-topic" dir="auto">
        {topic}
      </span>
      <span className="voice-agenda-place">{place}</span>
      {open ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
    </button>
  )
}

function Topics({ id, topics }: { id: string; topics: readonly VoiceTopic[] }) {
  return (
    <ol id={id} className="voice-agenda" aria-label="Topics">
      {topics.map(({ state, text }, index) => (
        <li key={index} className={`voice-topic--${state}`} aria-current={state === 'now' || undefined}>
          <span className="voice-topic-mark">{state === 'done' ? <Check aria-hidden /> : null}</span>
          <span dir="auto">{text}</span>
          <span className="bx-visually-hidden">, {TOPIC_STATES[state]}</span>
        </li>
      ))}
    </ol>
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
  oneVoice,
  ignoring,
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
  /** It hears only them. */
  oneVoice: boolean
  /** And just ignored somebody else. */
  ignoring: boolean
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
      {/* A film would be told of all the time. */}
      <span role="status" className={cx(listening && ignoring && 'bx-visually-hidden')}>
        {!listening ? 'Starting…' : oneVoice ? 'Listening to you' : 'Listening'}
      </span>
      {listening && ignoring && <span aria-hidden>Ignoring another voice</span>}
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
