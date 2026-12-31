import {
  api,
  ApiError,
  isTransient,
  type ChosenRecognizer,
  type ModelChoice,
  type Queued,
  type TalkWith,
  type VoiceEvent,
  type VoicePurpose,
} from '../api'
import { hearInterim, hearPhrase, hearSpeech, newKey, timingOf, type Hearing } from './hearing'
import { Interrupter } from './interrupter'
import type { Heard } from './own'
import { ProviderRecognizer } from './provider'
import {
  BrowserRecognizer,
  type Ignored,
  type Language,
  type PhraseTimes,
  type Problem,
  type Recognizer,
  type RecognizerEvents,
} from './recognition'
import { Speaker } from './speaker'
import { addEvent, addText, EMPTY, hasNews, isDue, type VoiceState } from './state'

/** How long nothing more is said (or typed in the draft) before the turn is over, in ms. */
const TURN_MS = 1_000
/** The same before it tells the session's news by itself, also after its last answer: the user may want to
 * say something to that. */
const NEWS_MS = 2_000
/** The same for a message that's held as the user talks on another page, which may be gone. */
const HELD_ELSEWHERE_MS = 20_000
/** How long after the last keystroke an edit of the draft is saved, in ms. */
const EDIT_SAVE_MS = 500
/** How long before its first text a phrase began, about, where the recognizer doesn't tell, in ms. */
const BEFORE_TEXT_MS = 1_500
/** How long after the spoken answer a voice that goes on is the user's without words of it, in ms. */
const GOES_ON_MS = 1_000
/** How long words that were too few to interrupt it are kept, for the ones that follow, in ms. */
const HELD_MS = 5_000
/** How long the recognizer may be off, such as between two phrases, before talking counts as not
 * working, in ms. */
const DEAF_MS = 1_500
/** The wait before trying again what the connection failed, in ms: doubled each time. */
const RETRY_MIN_MS = 1_000
const RETRY_MAX_MS = 15_000

/** How long after a question a short answer is likely, in ms. */
const ANSWER_MS = 15_000
/** How long it shows that another voice was ignored, in ms. */
const IGNORED_MS = 2_500
/** How many of those are kept for the debug view. */
const MAX_IGNORED = 500

/** The events of somebody talking. */
const SAID: ReadonlySet<VoiceEvent['kind']> = new Set([
  'heard',
  'call_finished',
  'call_cancelled',
  'action_held',
  'speaking_started',
  'speaking_ended',
])

const since = (at: number) => Math.max(0, Math.round(Date.now() - at))

/** What the panel shows. */
export type VoiceView = {
  state: VoiceState
  /** Whom the user talks with, null until it's known. There's a draft only with the separate model. */
  talkWith: TalkWith | null
  /** Everything stored before the panel opened has come. */
  ready: boolean
  /** The backend can't be reached: what's said is kept here and sent once it can. */
  offline: boolean
  listening: boolean
  problem: Problem | null
  /** Why, where the problem alone doesn't say. */
  problemMessage: string | null
  /** What listens: the provider chosen in the settings, or null for the browser. Undefined until it's
   * known. */
  recognizer: ChosenRecognizer | null | undefined
  /** There's speech whose text is still to come. */
  pending: boolean
  /** What's being said now. */
  interim: string
  /** Phrases on their way to the backend. */
  unsent: Phrase[]
  /** The draft as the user typed it, until it's stored. */
  edit: string | null
  sending: boolean
  /** Why the backend refused something. */
  error: string | null
  /** The events so far, for the debug view: since the last draft was sent, or, with `complete`, from
   * the first on. */
  events: VoiceEvent[]
  complete: boolean
  /** Why the events before weren't loaded. */
  historyError: string | null
  /** What was said before those, as far back as it was scrolled to. */
  older: Older
  /** The answers are read aloud. Undefined until it's known. */
  speak: boolean | undefined
  /** An answer is read now. */
  speaking: boolean
  /** It paused at a sound, until it's known whether that's the user. */
  paused: boolean
  /** Talking interrupts it: it listens while it speaks. */
  canTalk: boolean
  /** It listens only to the user's voice. */
  oneVoice: boolean
  /** The user recorded their voice, so it could. */
  ownVoice: boolean
  /** It's to listen to everyone all the same, until the panel is closed. */
  everyone: boolean
  /** Another voice was just ignored. */
  ignoring: boolean
  /** All those that were, while this page was open. */
  ignored: readonly Ignored[]
  /** Why the last one wasn't read. */
  speechProblem: string | null
  /** How the phrase that's being said now is heard. */
  hearing: Hearing | null
  /** How far the clock the events have their times from is ahead of this one, in ms. */
  skew: number
}

/** What was said before the first of the view's `events`, oldest first: only what the thread shows. */
export type Older = { events: VoiceEvent[]; more: boolean; loading: boolean; error: string | null }

/** A phrase the user said: what's known of how it was heard, and when its final text came. */
export type Phrase = { key: string; text: string; language: Language | null; hearing: Hearing; at: number }

/** What sending the draft gave: the queued message, or null when the answer was lost. */
export type Sent = { item: Queued; sent: boolean } | null

/**
 * The voice conversation of a session while its panel is open: listens, sends the backend what was
 * said and when a turn is over, and follows the events that come of it.
 *
 * What goes to the backend goes one after another, and again until it gets there: a turn ends after
 * its phrases, and nothing said is lost while the connection is.
 */
export class VoiceConversation {
  private readonly session: number
  /** Null until it's known what to listen with, and after a problem. */
  private recognizer: Recognizer | null = null
  private language: Language = 'en'
  /** The settings are being asked what to listen with. */
  private choosing = false
  private readonly listeners = new Set<() => void>()
  /** The events' stream, while the panel is open; each opening has its own. */
  private stream = new AbortController()
  private view: VoiceView = {
    state: EMPTY,
    talkWith: null,
    ready: false,
    offline: false,
    listening: false,
    problem: null,
    problemMessage: null,
    recognizer: undefined,
    pending: false,
    interim: '',
    unsent: [],
    edit: null,
    sending: false,
    error: null,
    events: [],
    complete: false,
    historyError: null,
    older: { events: [], more: true, loading: false, error: null },
    speak: undefined,
    speaking: false,
    paused: false,
    canTalk: false,
    oneVoice: false,
    ownVoice: false,
    everyone: false,
    ignoring: false,
    ignored: [],
    speechProblem: null,
    hearing: null,
    skew: 0,
  }
  private closed = false
  /** The recognizer failed while it spoke: it listens in turns with it from then on. */
  private inTurns = false
  private deafTimer: number | undefined
  /** The voice that's heard now may be its own. */
  private maybeOwn = false
  private goesOnTimer: number | undefined
  private ignoringTimer: number | undefined
  /** Phrases that may be the user's, though they had too few words to tell. */
  private held: { phrase: Phrase; sure: boolean }[] = []
  private queue: Promise<void> = Promise.resolve()
  /** Wake what waits to try again. */
  private readonly waiting = new Set<() => void>()
  /** When the user last spoke or typed, as `performance.now()`. */
  private lastActivity = 0
  /** When something was last said by either, here or on another page. */
  private lastSaid = 0
  /** The user talked on here while a message was counted down. */
  private heldHere = false
  /** The last event from before the panel was opened: older news aren't told by themselves. */
  private openedAt: number | null = null
  private turnTimer: number | undefined
  /** The backend was told that the turn is over, and nothing happened since. */
  private turnAsked = false
  /** A turn or a cancel is on its way. */
  private turning = false
  private cancelling = false
  private editTimer: number | undefined
  /** The event that set the draft that `edit` changes. */
  private editBase: number | null = null
  /** The edit sent last, so it isn't sent twice. */
  private savedEdit: string | null = null
  /** What the draft is sent with, and who hears that it was, when the user says to send it. */
  private model: ModelChoice
  private onSent: (sent: Sent) => void = () => {}
  /** The phrases said here, by their keys: only what answers those is read aloud. Another page of the
   * session's, maybe on another device in the room, reads its own. */
  private readonly said = new Set<string>()

  private readonly speaker = new Speaker({
    onHush: async () => {
      if (!this.view.speaking) this.set({ speaking: true })
      if (!this.inTurns) return
      this.set({ canTalk: false })
      await this.recognizer?.stop()
    },
    onBetween: () => this.interrupter.between(),
    onQuiet: () => {
      if (!this.view.speaking) return
      this.lastSaid = performance.now()
      this.set({ speaking: false })
      if (this.closed) return
      this.recognizer?.hearEveryone(this.view.everyone)
      if (this.inTurns) this.recognizer?.start(this.language)
      this.expectAnswer()
      // Its own voice would be over: the user's mustn't wait for the text, as what's about to be sent
      // doesn't.
      window.clearTimeout(this.goesOnTimer)
      this.goesOnTimer = window.setTimeout(() => {
        if (this.maybeOwn && this.view.pending && !this.view.speaking) this.usersVoice()
      }, GOES_ON_MS)
    },
    onStart: ({ at, ...start }) => {
      this.interrupter.begin()
      this.held = []
      this.enqueue(() => api.voice.speaking(this.session, { ...start, waited: since(at) }))
    },
    onPause: ({ at, key, ...pause }) => {
      const heard = this.interrupter.end()
      if (!pause.by) this.held = this.held.filter(({ sure }) => sure)
      this.enqueue(() => api.voice.speakingPaused(this.session, key, { ...pause, heard, waited: since(at) }))
    },
    onEnd: ({ at, key, ...end }) =>
      this.enqueue(() => api.voice.speakingEnded(this.session, key, { ...end, waited: since(at) })),
    onProblem: (speechProblem) => {
      if (speechProblem !== this.view.speechProblem) this.set({ speechProblem })
    },
  })

  private readonly interrupter = new Interrupter(this.speaker, (paused) => this.set({ paused }))

  constructor(session: number, model: ModelChoice) {
    this.session = session
    this.model = model
  }

  private readonly heard: RecognizerEvents = {
    onInterim: (interim) => this.onInterim(interim),
    onPhrase: (text, language, times) => this.onPhrase(text, language, times),
    onSpeech: (speaking, at) => this.onSpeech(speaking, at),
    onPending: (pending) => {
      if (!pending) this.maybeOwn = false
      this.set({ pending })
      this.interrupter.setPending(pending)
    },
    // A voice that isn't the user's, or a noise, doesn't pause it: the recognizer tells of theirs.
    onSound: (sound) => {
      if (!this.onlyUser()) this.interrupter.hear(sound)
    },
    onOneVoice: (oneVoice) => {
      // The recording may be made or deleted elsewhere while the panel is open.
      this.set({ oneVoice, ownVoice: oneVoice || (this.view.everyone && this.view.ownVoice) })
    },
    onIgnored: (ignored) => {
      this.set({ ignoring: true, ignored: [...this.view.ignored, ignored].slice(-MAX_IGNORED) })
      window.clearTimeout(this.ignoringTimer)
      this.ignoringTimer = window.setTimeout(() => this.set({ ignoring: false }), IGNORED_MS)
    },
    // Once it ends, what was being said came as a phrase.
    onListening: (listening) => {
      this.set(listening ? { listening } : { listening, hearing: null, oneVoice: false })
      window.clearTimeout(this.deafTimer)
      if (listening) this.set({ canTalk: true })
      else this.deafTimer = window.setTimeout(() => this.set({ canTalk: false }), DEAF_MS)
    },
    onProblem: (problem, message) => this.fail(problem, message),
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  getView = () => this.view

  open() {
    this.closed = false
    this.openedAt = null
    this.stream = new AbortController()
    void this.follow(this.stream.signal)
    window.addEventListener('pagehide', this.onPageHide)
    window.addEventListener('online', this.onOnline)
    navigator.mediaDevices?.addEventListener('devicechange', this.onDevices)
    if (this.view.speak) this.speaker.unlock()
  }

  /** Reads the answers aloud from now on, or falls silent at once. */
  setSpeak(speak: boolean) {
    this.set({ speak, speechProblem: null })
    this.recognizer?.speakOver(speak)
    if (!speak) return this.speaker.cut('off')
    if (this.closed) return
    this.speaker.unlock()
    this.readReply()
  }

  /** Whether the user recorded their voice. */
  setOwnVoice(ownVoice: boolean) {
    this.set({ ownVoice })
  }

  /** Listens to everyone, or again only to the user. While it speaks, others can't cut that off yet: it
   * listens to them once it's quiet. */
  hearEveryone(everyone: boolean) {
    this.set({ everyone })
    if (!everyone || !this.view.speaking) this.recognizer?.hearEveryone(everyone)
  }

  /** Only the user is to be heard, though it may still be on its way to that. */
  private onlyUser() {
    const { oneVoice, ownVoice, everyone, recognizer } = this.view
    return oneVoice || (ownVoice && !everyone && recognizer?.ready?.one_voice === true)
  }

  /** After a question, a word or two are likely the user's answer. */
  private expectAnswer() {
    const { state } = this.view
    if (!state.calls.reply && /\?\s*$/.test(state.reply.text)) this.recognizer?.expect(ANSWER_MS)
  }

  /** What a call took as said to somebody else was for it: it's answered then. */
  forMe(call: number) {
    const key = newKey()
    this.said.add(key)
    this.enqueue(() => api.voice.forMe(this.session, call, key))
  }

  private onDevices = () => this.interrupter.reset()

  /** Falls silent, to listen to the user. */
  interrupt() {
    this.speaker.cut('click')
    if (!this.recognizer) this.listen(this.language)
  }

  /** Reads the answer that's being written, if it's to something that was said here. */
  private readReply() {
    const { heard, calls } = this.view.state
    const { reply } = calls
    const phrase = heard.find(({ id }) => id === reply?.through)
    // News come to every page, but where the user talks on another, that one reads them.
    const isNews = reply?.news !== undefined && this.openedAt !== null && reply.through <= this.openedAt
    if (!this.view.speak || this.closed || !reply || !(isNews || (phrase && this.said.has(phrase.key)))) return
    this.speaker.begin(reply.id, this.language)
    this.speaker.write(reply.id, reply.text, false)
  }

  /** What to send with, and whom to tell, from now on. */
  sendWith(model: ModelChoice, onSent: (sent: Sent) => void) {
    this.model = model
    this.onSent = onSent
  }

  /** Listens, or goes on in another language. */
  listen(language: Language) {
    if (this.closed) return
    this.language = language
    // It goes on in it once it's quiet.
    if (this.recognizer && this.inTurns && this.view.speaking) return
    if (this.recognizer) this.recognizer.start(language)
    else void this.choose()
  }

  /** Listens with what the settings say now. When that's not there it stays silent and says so:
   * another recognizer would take the sound elsewhere. */
  private async choose() {
    this.set({ problem: null, problemMessage: null })
    if (this.choosing) return
    this.choosing = true
    try {
      const chosen = await api.voice.recognizer()
      this.set({ recognizer: chosen })
      if (chosen && !chosen.ready) return this.fail('provider', chosen.problem ?? undefined)
      this.recognizer = chosen?.ready
        ? new ProviderRecognizer(this.heard, chosen.ready)
        : new BrowserRecognizer(this.heard)
      this.inTurns = false
      this.recognizer.speakOver(this.view.speak ?? false)
      this.recognizer.hearEveryone(this.view.everyone)
      // Closed meanwhile, it waits to be opened again.
      if (!this.closed) this.recognizer.start(this.language)
    } catch (err) {
      this.fail('setting', err instanceof Error ? err.message : String(err))
    } finally {
      this.choosing = false
    }
  }

  private fail(problem: Problem, message?: string) {
    // Some can't listen while the page makes sounds: it goes on once it's quiet.
    if (this.view.speaking && !this.inTurns && (problem === 'no-microphone' || problem === 'no-service')) {
      this.inTurns = true
      this.set({ canTalk: false })
      return
    }
    this.recognizer = null
    this.set({ oneVoice: false, problem, problemMessage: message ?? null })
  }

  /** Stops listening. What was said is still kept and answered. */
  async close() {
    this.closed = true
    const { stream } = this
    window.clearTimeout(this.turnTimer)
    window.clearTimeout(this.goesOnTimer)
    window.clearTimeout(this.ignoringTimer)
    navigator.mediaDevices?.removeEventListener('devicechange', this.onDevices)
    this.speaker.close()
    this.set({ speaking: false })
    // Nobody would see it to stop it.
    this.stopAction('left')
    await this.recognizer?.stop()
    this.saveEdit()
    if (this.view.unsent.length > 0 || (isDue(this.view.state, this.purposes()) && !this.turnAsked)) this.endTurn()
    await this.queue
    stream.abort()
    // Opened again meanwhile, it needs them.
    if (!this.closed) return
    window.removeEventListener('pagehide', this.onPageHide)
    window.removeEventListener('online', this.onOnline)
  }

  /** The user typed in the draft. */
  edit(text: string) {
    if (this.view.edit === null) this.editBase = this.view.state.draft.id
    this.savedEdit = null
    this.set({ edit: text })
    this.activity('edit')
    window.clearTimeout(this.editTimer)
    this.editTimer = window.setTimeout(this.saveEdit, EDIT_SAVE_MS)
  }

  /** Doesn't send the draft, though the user said to, or the message for the session. */
  cancelAction() {
    this.stopAction('user')
  }

  private stopAction(by: 'user' | 'left') {
    const { action } = this.view.state
    if (!action) return
    const cancel = () => api.voice.cancelAction(this.session, action.id, by)
    // At once, as there's little time: not after what else is on its way.
    cancel().catch((err: unknown) => {
      if (isTransient(err)) this.enqueue(cancel)
      else this.set({ error: err instanceof Error ? err.message : String(err) })
    })
  }

  /** Sends the draft to the session. */
  send() {
    if (this.view.sending) return
    const { model, onSent } = this
    this.speaker.cut('sent')
    this.saveEdit()
    this.set({ sending: true, error: null })
    let again = false
    this.enqueue(
      async () => {
        try {
          onSent(await api.voice.send(this.session, model))
        } catch (err) {
          // It got there the first time, though the answer didn't come back.
          if (again && err instanceof ApiError && err.status === 409) return onSent(null)
          again = true
          throw err
        }
      },
      // Sent, its event clears the draft first.
      (sent) => {
        if (!sent) this.set({ sending: false })
      },
    )
  }

  /** Loads the events from before those that came with the stream. */
  loadHistory = async () => {
    if (this.view.complete) return
    this.set({ historyError: null })
    try {
      const before = await api.voice.history(this.session)
      const last = before.at(-1)?.id ?? 0
      this.set({ events: [...before, ...this.view.events.filter(({ id }) => id > last)], complete: true })
    } catch (err) {
      this.set({ historyError: err instanceof Error ? err.message : String(err) })
    }
  }

  /** There may be more from before what the view has. Without a sending, the stream began at the first. */
  hasOlder({ ready, complete, events, older }: VoiceView) {
    return ready && !complete && older.more && events.some(({ kind }) => kind === 'sent')
  }

  /** Loads some more of what was said before. */
  loadOlder = async () => {
    const { events, older } = this.view
    if (older.loading || !this.hasOlder(this.view)) return
    const before = older.events.at(0)?.id ?? events[0].id
    this.set({ older: { ...older, loading: true, error: null } })
    try {
      const page = await api.voice.thread(this.session, before)
      this.set({ older: { events: [...page.events, ...older.events], more: page.has_more, loading: false, error: null } })
    } catch (err) {
      this.set({ older: { ...older, error: err instanceof Error ? err.message : String(err) } })
    }
  }

  /** Tries the calls that failed again. */
  retry() {
    this.set({ error: null })
    this.endTurn()
  }

  private set(changes: Partial<VoiceView>) {
    this.view = { ...this.view, ...changes }
    for (const listener of this.listeners) listener()
    this.schedule()
  }

  private onSpeech(speaking: boolean, at?: number) {
    const { hearing } = this.view
    if (speaking) this.maybeOwn = !this.view.oneVoice && this.interrupter.speech(at ?? Date.now(), at !== undefined)
    // One that knows the times only tells of its text after a pause, but that the user goes on at once:
    // what runs, and above all a draft about to be sent, mustn't wait for the text. One that doesn't may
    // take a noise for speech: that only matters to what's heard now.
    if (at !== undefined && !this.maybeOwn) {
      this.activity('speech')
      if (speaking) this.speaker.cut('speech')
    }
    // Its end may come after the final text: that's no new phrase.
    if (speaking || hearing) this.set({ hearing: hearSpeech(hearing, speaking, at ?? Date.now()) })
  }

  /** The voice that's heard is the user's. */
  private usersVoice(at?: number) {
    this.maybeOwn = false
    this.activity('speech', at)
    this.speaker.cut('speech')
  }

  private onInterim(text: string) {
    if (!text) return this.set({ interim: '' })
    const now = Date.now()
    const hearing = hearInterim(this.view.hearing, text, now)
    const verdict = this.judge(this.when(hearing, text, now), false)
    if (verdict && !verdict.users) return this.set({ interim: '', hearing })
    this.usersVoice()
    this.set({ interim: verdict?.text ?? text, hearing })
  }

  /** Whose words were heard, unless the recognizer knows them for the user's. */
  private judge(heard: Heard, final: boolean) {
    return this.view.oneVoice ? null : this.interrupter.judge(heard, final)
  }

  /** From when to when a text was heard, as far as that's known without the recognizer's times. */
  private when({ speechStart, interims }: Hearing, text: string, now: number): Heard {
    const first = interims.at(0)?.at ?? now
    return { text, start: speechStart ?? first - BEFORE_TEXT_MS, end: now, exact: false }
  }

  private onPhrase(text: string, language: Language | null, times?: PhraseTimes) {
    const at = Date.now()
    const { phrase: hearing, next } = times
      ? hearPhrase(this.view.hearing, times)
      : { phrase: this.view.hearing ?? hearSpeech(null, null, at), next: null }
    // Nothing was understood, such as of a noise.
    if (!text) return this.set({ hearing: next })
    const heard = times ? { text, start: times.start, end: times.end, exact: true } : this.when(hearing, text, at)
    const verdict = this.judge(heard, true)
    const phrase = { key: hearing.key, text: verdict?.text ?? text, language, hearing, at }
    if (verdict && !verdict.users) {
      if (verdict.maybe) this.held.push({ phrase, sure: verdict.maybe === 'sure' })
      return this.set({ hearing: next })
    }
    // With its times known, the quiet counts from when the user stopped, not from the text.
    const stopped = this.maybeOwn && times ? performance.now() - Math.max(0, at - times.end) : 0
    this.usersVoice(times && Math.max(this.lastActivity, stopped))
    const before = verdict ? this.held.filter(({ phrase }) => heard.start - phrase.at < HELD_MS) : []
    this.held = []
    this.set({ hearing: next })
    for (const said of [...before.map(({ phrase }) => phrase), phrase]) this.keep(said)
  }

  /** Sends a phrase of the user's to the backend. */
  private keep(phrase: Phrase) {
    this.said.add(phrase.key)
    this.set({ unsent: [...this.view.unsent, phrase] })
    this.enqueue(
      () => this.sendPhrase(phrase),
      // Stored, it's shown from its event; refused, the error says so.
      (stored) => {
        const known = this.view.state.heard.some(({ key }) => key === phrase.key)
        if (!stored || known) this.set({ unsent: this.view.unsent.filter(({ key }) => key !== phrase.key) })
      },
    )
  }

  private sendPhrase({ key, text, language, hearing, at }: Phrase) {
    return api.voice.heard(this.session, {
      key,
      text,
      ...(language && { language }),
      timing: timingOf(hearing, at, Date.now()),
    })
  }

  /** The user goes on: calls that run, or are about to, don't know what they say (or type). */
  private activity(by: 'speech' | 'edit', at = performance.now()) {
    this.lastActivity = at
    this.turnAsked = false
    const { calls, action } = this.view.state
    if (action?.message) this.heldHere = true
    const running = (action !== null && !action.held) || Object.keys(calls).length > 0
    if (this.cancelling || !(running || this.turning)) return
    this.cancelling = true
    this.enqueue(
      () => api.voice.cancel(this.session, by),
      () => {
        this.cancelling = false
      },
    )
  }

  /** What's to be called for what the user said. */
  private purposes(): VoicePurpose[] {
    return this.view.talkWith === 'session' ? ['reply'] : ['reply', 'draft']
  }

  /** Ends the turn once it's been quiet for long enough, if there's something to answer, to tell, or a
   * message that was held for what turned out a noise. */
  private schedule() {
    window.clearTimeout(this.turnTimer)
    const { state, interim, pending, unsent, edit, sending } = this.view
    if (this.closed || this.turnAsked || interim || pending || sending) return
    if (edit !== null && edit !== this.savedEdit) return
    const after = (at: number, ms: number) => {
      this.turnTimer = window.setTimeout(() => this.endTurn(), Math.max(0, ms - (performance.now() - at)))
    }
    if (unsent.length > 0 || isDue(state, this.purposes())) return after(this.lastActivity, TURN_MS)
    if (state.action?.held) {
      return this.heldHere ? after(this.lastActivity, TURN_MS) : after(this.lastSaid, HELD_ELSEWHERE_MS)
    }
    if (this.view.talkWith !== 'session' || this.openedAt === null || this.view.speaking) return
    if (hasNews(state, this.openedAt)) after(Math.max(this.lastActivity, this.lastSaid), NEWS_MS)
  }

  private endTurn() {
    this.turnAsked = true
    this.turning = true
    this.enqueue(
      () => api.voice.turn(this.session, this.model),
      () => {
        this.turning = false
      },
    )
  }

  private saveEdit = () => {
    window.clearTimeout(this.editTimer)
    const { edit } = this.view
    if (edit === null || edit === this.savedEdit) return
    this.savedEdit = edit
    this.enqueue(
      () => api.voice.saveDraft(this.session, edit, this.editBase),
      (stored) => {
        // Refused (it's too long): it stays, and the error says why.
        if (!stored && this.savedEdit === edit) this.savedEdit = null
        else this.schedule()
      },
    )
  }

  /** Does something once what came before it is done, trying again while the connection fails.
   * `after` hears whether the backend took it. */
  private enqueue(run: () => Promise<unknown>, after: (done: boolean) => void = () => {}) {
    this.queue = this.queue.then(async () => {
      for (let wait = RETRY_MIN_MS; ; wait = Math.min(wait * 2, RETRY_MAX_MS)) {
        try {
          await run()
          if (this.view.offline) this.set({ offline: false })
          after(true)
          return
        } catch (err) {
          if (!isTransient(err)) {
            this.set({ error: err instanceof Error ? err.message : String(err) })
            after(false)
            return
          }
          this.set({ offline: true })
          await this.pause(wait)
        }
      }
    })
  }

  private pause(ms: number) {
    return new Promise<void>((resolve) => {
      const done = () => {
        window.clearTimeout(timer)
        this.waiting.delete(done)
        resolve()
      }
      const timer = window.setTimeout(done, ms)
      this.waiting.add(done)
    })
  }

  private onOnline = () => {
    for (const wake of [...this.waiting]) wake()
  }

  /** The page goes away: what's still in it is sent without waiting for an answer. */
  private onPageHide = () => {
    this.recognizer?.abort()
    // The browser's voice would go on without the page.
    this.speaker.cut('left')
    this.stopAction('left')
    this.saveEdit()
    // The queue may never get to them. A phrase that did get there is kept once.
    for (const phrase of this.view.unsent) this.sendPhrase(phrase).catch(() => {})
    const { edit } = this.view
    if (edit !== null) api.voice.saveDraft(this.session, edit, this.editBase).catch(() => {})
  }

  /** Follows the conversation's events, again and again when the stream breaks off. */
  private async follow(signal: AbortSignal) {
    let wait = RETRY_MIN_MS
    while (!signal.aborted) {
      try {
        for await (const event of await api.voice.events(this.session, this.view.state.last || undefined, { signal })) {
          // Opened again, the new stream tells all of it.
          if (signal !== this.stream.signal) return
          wait = RETRY_MIN_MS
          if (event.type === 'ready') {
            this.openedAt ??= this.view.state.last
            this.set({
              ready: true,
              offline: false,
              skew: Date.parse(event.now) - Date.now(),
              talkWith: event.talk_with,
            })
          }
          else if (event.type === 'text') this.onText(event.call, event.text, event.whole)
          else this.onEvent(event)
        }
      } catch (err) {
        if (signal.aborted) return
        if (err instanceof ApiError && !isTransient(err)) {
          this.set({ error: err.message })
          return
        }
        this.set({ offline: true })
      }
      await this.pause(wait)
      wait = Math.min(wait * 2, RETRY_MAX_MS)
    }
  }

  private onText(call: number, text: string, whole: boolean) {
    this.set({ state: addText(this.view.state, call, text, whole) })
    const { reply } = this.view.state.calls
    if (reply?.id === call) this.speaker.write(call, reply.text, false)
  }

  private onEvent(event: VoiceEvent) {
    const { sending } = this.view
    const changes: Partial<VoiceView> = { state: addEvent(this.view.state, event) }
    // The history may have it already.
    if (event.id > (this.view.events.at(-1)?.id ?? 0)) changes.events = [...this.view.events, event]
    if (event.kind === 'heard') changes.unsent = this.view.unsent.filter(({ key }) => key !== event.key)
    if (event.kind === 'call_cancelled' || event.kind === 'for_me') this.turnAsked = false
    // To be told once it's quiet, or decided about.
    if (event.kind === 'session_news' || event.kind === 'action_held') this.turnAsked = false
    // It may have been changed in the settings.
    if (event.kind === 'call_started' && event.branch) changes.talkWith = 'session'
    if (event.kind === 'call_started' && event.purpose === 'draft') changes.talkWith = 'model'
    if (SAID.has(event.kind)) this.lastSaid = performance.now()
    if (event.kind === 'action_started') this.heldHere = false
    // What it cut off is still to be answered, or drafted.
    if (event.kind === 'call_finished' && event.not_for_me) this.turnAsked = false
    if (event.kind === 'sent') Object.assign(changes, { edit: null, sending: false })
    if (event.kind === 'edited' && this.view.edit !== null) {
      // The draft is the user's now, unless they typed on since: then they did on top of it.
      if (event.text === this.view.edit) changes.edit = null
      else this.editBase = event.id
      this.turnAsked = false
    }
    this.set(changes)
    this.readAlong(event)
    // Sent just now by what the user said: no answer tells the page, as it does for Send.
    if (event.kind === 'sent' && event.action !== undefined && this.view.ready && !sending) this.onSent(null)
    if (event.kind === 'message_sent' && this.view.ready) this.onSent(null)
  }

  /** What an event means for the answer that's read. */
  private readAlong(event: VoiceEvent) {
    switch (event.kind) {
      case 'call_started':
        if (event.purpose === 'reply') this.readReply()
        break
      case 'call_finished':
        if (event.purpose !== 'reply') break
        this.speaker.write(event.call, event.text, true)
        if (!event.not_for_me) this.expectAnswer()
        // Unless they talk on, or it's about to answer something else.
        else if (!this.view.pending && !this.view.interim && this.view.unsent.length === 0 && !isDue(this.view.state, ['reply'])) {
          this.speaker.goOn()
        }
        break
      case 'call_cancelled':
      case 'call_failed':
        if (event.purpose !== 'reply') break
        this.speaker.cut('cancelled')
        // Whether what cut off the one before was for it is never known then.
        if (event.kind === 'call_failed') this.speaker.leave()
        break
      // The user talks, maybe to another page.
      case 'heard':
        this.speaker.cut('speech')
        break
      // It's answered now, instead of what was read.
      case 'for_me':
        this.speaker.cut('click')
        break
      // They have to be heard at once, to stop it by talking. A message is told of by the answer, which
      // goes on.
      case 'action_started':
        if (event.name === 'send_draft') this.speaker.cut('sent')
        break
      case 'sent':
        this.speaker.cut('sent')
    }
  }
}
