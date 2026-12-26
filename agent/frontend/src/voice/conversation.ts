import { api, ApiError, isTransient, type ModelChoice, type Queued, type VoiceEvent } from '../api'
import { hearInterim, hearSpeech, timingOf, type Hearing } from './hearing'
import { BrowserRecognizer, type Language, type Problem, type Recognizer } from './recognition'
import { addEvent, addText, EMPTY, isDue, type VoiceState } from './state'

/** How long nothing more is said (or typed in the draft) before the turn is over, in ms. */
const TURN_MS = 1_000
/** How long after the last keystroke an edit of the draft is saved, in ms. */
const EDIT_SAVE_MS = 500
/** The wait before trying again what the connection failed, in ms: doubled each time. */
const RETRY_MIN_MS = 1_000
const RETRY_MAX_MS = 15_000

/** What the panel shows. */
export type VoiceView = {
  state: VoiceState
  /** Everything stored before the panel opened has come. */
  ready: boolean
  /** The backend can't be reached: what's said is kept here and sent once it can. */
  offline: boolean
  listening: boolean
  problem: Problem | null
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
  /** How the phrase that's being said now is heard. */
  hearing: Hearing | null
  /** How far the clock the events have their times from is ahead of this one, in ms. */
  skew: number
}

/** A phrase the user said: what's known of how it was heard, and when its final text came. */
export type Phrase = { key: string; text: string; language: Language; hearing: Hearing; at: number }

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
  private readonly recognizer: Recognizer
  private readonly listeners = new Set<() => void>()
  /** The events' stream, while the panel is open; each opening has its own. */
  private stream = new AbortController()
  private view: VoiceView = {
    state: EMPTY,
    ready: false,
    offline: false,
    listening: false,
    problem: null,
    interim: '',
    unsent: [],
    edit: null,
    sending: false,
    error: null,
    events: [],
    complete: false,
    historyError: null,
    hearing: null,
    skew: 0,
  }
  private closed = false
  private queue: Promise<void> = Promise.resolve()
  /** Wake what waits to try again. */
  private readonly waiting = new Set<() => void>()
  /** When the user last spoke or typed, as `performance.now()`. */
  private lastActivity = 0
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

  constructor(session: number, model: ModelChoice) {
    this.session = session
    this.model = model
    this.recognizer = new BrowserRecognizer({
      onInterim: this.onInterim,
      onPhrase: this.onPhrase,
      onSpeech: this.onSpeech,
      // Once it ends, what was being said came as a phrase.
      onListening: (listening) => this.set(listening ? { listening } : { listening, hearing: null }),
      onProblem: (problem) => this.set({ problem }),
    })
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  getView = () => this.view

  open() {
    this.closed = false
    this.stream = new AbortController()
    void this.follow(this.stream.signal)
    window.addEventListener('pagehide', this.onPageHide)
    window.addEventListener('online', this.onOnline)
  }

  /** What to send with, and whom to tell, from now on. */
  sendWith(model: ModelChoice, onSent: (sent: Sent) => void) {
    this.model = model
    this.onSent = onSent
  }

  /** Listens, or goes on in another language. */
  listen(language: Language) {
    if (this.closed) return
    this.set({ problem: null })
    this.recognizer.start(language)
  }

  /** Stops listening. What was said is still kept and answered. */
  async close() {
    this.closed = true
    const { stream } = this
    window.clearTimeout(this.turnTimer)
    // Nobody would see it to stop it.
    this.stopAction('left')
    await this.recognizer.stop()
    this.saveEdit()
    if (this.view.unsent.length > 0 || (isDue(this.view.state) && !this.turnAsked)) this.endTurn()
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

  /** Doesn't send the draft, though the user said to. */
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

  private onSpeech = (speaking: boolean) => {
    const { hearing } = this.view
    // Its end may come after the final text: that's no new phrase.
    if (speaking || hearing) this.set({ hearing: hearSpeech(hearing, speaking, Date.now()) })
  }

  private onInterim = (interim: string) => {
    if (interim) this.activity('speech')
    this.set(interim ? { interim, hearing: hearInterim(this.view.hearing, interim, Date.now()) } : { interim })
  }

  private onPhrase = (text: string, language: Language) => {
    this.activity('speech')
    const at = Date.now()
    const hearing = this.view.hearing ?? hearSpeech(null, null, at)
    const phrase = { key: hearing.key, text, language, hearing, at }
    this.set({ unsent: [...this.view.unsent, phrase], hearing: null })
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
    return api.voice.heard(this.session, { key, text, language, timing: timingOf(hearing, at, Date.now()) })
  }

  /** The user goes on: calls that run, or are about to, don't know what they say (or type). */
  private activity(by: 'speech' | 'edit') {
    this.lastActivity = performance.now()
    this.turnAsked = false
    const { calls, action } = this.view.state
    const running = action !== null || Object.keys(calls).length > 0
    if (this.cancelling || !(running || this.turning)) return
    this.cancelling = true
    this.enqueue(
      () => api.voice.cancel(this.session, by),
      () => {
        this.cancelling = false
      },
    )
  }

  /** Ends the turn once it's been quiet for long enough, if there's something to answer. */
  private schedule() {
    window.clearTimeout(this.turnTimer)
    const { state, interim, unsent, edit, sending } = this.view
    if (this.closed || this.turnAsked || interim || sending) return
    if (unsent.length === 0 && !isDue(state)) return
    if (edit !== null && edit !== this.savedEdit) return
    const quiet = performance.now() - this.lastActivity
    this.turnTimer = window.setTimeout(() => this.endTurn(), Math.max(0, TURN_MS - quiet))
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
    this.recognizer.abort()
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
            this.set({ ready: true, offline: false, skew: Date.parse(event.now) - Date.now() })
          }
          else if (event.type === 'text') this.set({ state: addText(this.view.state, event.call, event.text, event.whole) })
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

  private onEvent(event: VoiceEvent) {
    const { sending } = this.view
    const changes: Partial<VoiceView> = { state: addEvent(this.view.state, event) }
    // The history may have it already.
    if (event.id > (this.view.events.at(-1)?.id ?? 0)) changes.events = [...this.view.events, event]
    if (event.kind === 'heard') changes.unsent = this.view.unsent.filter(({ key }) => key !== event.key)
    if (event.kind === 'call_cancelled') this.turnAsked = false
    if (event.kind === 'sent') Object.assign(changes, { edit: null, sending: false })
    if (event.kind === 'edited' && this.view.edit !== null) {
      // The draft is the user's now, unless they typed on since: then they did on top of it.
      if (event.text === this.view.edit) changes.edit = null
      else this.editBase = event.id
      this.turnAsked = false
    }
    this.set(changes)
    // Sent just now by what the user said: no answer tells the page, as it does for Send.
    if (event.kind === 'sent' && event.action !== undefined && this.view.ready && !sending) this.onSent(null)
  }
}
