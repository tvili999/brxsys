/** Turning speech into text: the interface the voice panel uses, and the browser's own recognition
 * behind it. The other one is a speech-to-text provider's (see `provider.ts`). */

import { openMicrophone, type Microphone } from '@brxsys/client'

export type Language = 'hu' | 'en'

/** Why listening stopped, or can't start:
 * - `refused`: the browser or the user doesn't let the page use the microphone;
 * - `no-microphone`: there's none, or it can't be used;
 * - `network`: the recognition service can't be reached;
 * - `no-service`: the browser has no recognition service that works;
 * - `language`: the service doesn't know the language;
 * - `insecure`: the browser gives microphones only to pages on HTTPS or localhost;
 * - `lost`: the connection to the backend broke;
 * - `provider`: the chosen provider or its model can't listen, or gave up; a message says why;
 * - `setting`: what's chosen in the settings couldn't be read; a message says why. */
export type Problem =
  | 'refused'
  | 'no-microphone'
  | 'network'
  | 'no-service'
  | 'language'
  | 'insecure'
  | 'lost'
  | 'provider'
  | 'setting'

/** When a phrase was said (as `Date.now()`), how long recognizing it took, in ms, and whether it's the
 * last one of its stretch of speech: without a pause, a long one is cut. */
export type PhraseTimes = { start: number; end: number; took: number; last: boolean }

/** Speech that wasn't the user's; `score` is from 0 to 1, or null where it wasn't looked at. */
export type Ignored = { start: number; end: number; score: number | null }

export type RecognizerEvents = {
  /** What's being said, as understood so far: it may still change. Empty once it's final. */
  onInterim: (text: string) => void
  /** A phrase that won't change any more, and the language it was understood in, if that's known. A
   * recognizer that knows the times also tells of speech it understood nothing of: the text is empty
   * then. */
  onPhrase: (text: string, language: Language | null, times?: PhraseTimes) => void
  /** The user started or stopped speaking. Not every recognizer tells, nor for every phrase. One that
   * knows better than from when it tells says when it was. */
  onSpeech: (speaking: boolean, at?: number) => void
  /** Whether there's speech whose text is still to come: the user's turn isn't over. Not every
   * recognizer tells. */
  onPending: (pending: boolean) => void
  /** Each piece of what the microphone hears, 16,000 samples a second, without the page's own sounds as
   * far as the browser can cancel those. Not every recognizer has it. */
  onSound: (sound: Int16Array) => void
  /** Whether it hears the user now. */
  onListening: (listening: boolean) => void
  /** Whether it tells the user's voice from others: then all of the above is only about theirs. */
  onOneVoice: (oneVoice: boolean) => void
  /** Another voice was heard, from when to when, and how much it was like the user's. */
  onIgnored: (ignored: Ignored) => void
  /** It stopped by itself, and stays stopped until it's started again. */
  onProblem: (problem: Problem, message?: string) => void
}

/** Listens from `start` until `stop`, however long the pauses. Every word understood comes in a
 * phrase, also what was still interim when it stopped. */
export interface Recognizer {
  /** Starts listening, or goes on in another language. */
  start: (language: Language) => void
  /** Whether the page speaks from time to time, while it listens. */
  speakOver: (speaks: boolean) => void
  /** Listens to everyone, also when it could listen to the user alone. */
  hearEveryone: (everyone: boolean) => void
  /** A short answer is likely in the next so many ms. */
  expect: (ms: number) => void
  /** Stops, and resolves once the last phrase has come. */
  stop: () => Promise<void>
  /** Stops at once, for a page that goes away: what's understood of the last phrase comes before it
   * returns. */
  abort: () => void
}

type BrowserResult = { isFinal: boolean; 0: { transcript: string } }
type BrowserRecognition = {
  lang: string
  continuous: boolean
  interimResults: boolean
  onstart: (() => void) | null
  onend: (() => void) | null
  onspeechstart: (() => void) | null
  onspeechend: (() => void) | null
  onresult: ((event: { results: ArrayLike<BrowserResult> }) => void) | null
  onerror: ((event: { error: string }) => void) | null
  start: (track?: MediaStreamTrack) => void
  stop: () => void
  abort: () => void
}
type BrowserWindow = { SpeechRecognition?: new () => BrowserRecognition; webkitSpeechRecognition?: new () => BrowserRecognition }

function browserRecognition() {
  const { SpeechRecognition, webkitSpeechRecognition } = window as unknown as BrowserWindow
  return SpeechRecognition ?? webkitSpeechRecognition
}

/** Whether the browser says it can recognize speech. It may still have no service that does. */
export const canRecognize = () => browserRecognition() !== undefined

const LOCALES: Record<Language, string> = { hu: 'hu-HU', en: 'en-US' }

/** What the browser's errors mean. The others (a silence, being cut off) just end it: it's started
 * again. */
const PROBLEMS: Record<string, Problem> = {
  'not-allowed': 'refused',
  'service-not-allowed': 'no-service',
  'audio-capture': 'no-microphone',
  network: 'network',
  'language-not-supported': 'language',
}

/** Ended sooner than this without a word, it didn't work: the next start waits, longer each time,
 * and after a few there's no point in going on. */
const SHORT_MS = 1_000
const RETRY_MIN_MS = 250
const MAX_SHORT_RUNS = 6
/** How long the browser may take to give the last phrase after it's told to stop. */
const STOP_MS = 2_000

const isAndroid = () => /android/i.test(navigator.userAgent)

/** The browser's `SpeechRecognition`. It ends by itself after a pause (or a minute, or when a phone's
 * screen is off), so it's started again until it's told to stop.
 *
 * It records by itself, with the page's own voice in it. Chrome on computers can be given the page's
 * microphone instead (seen in Chrome 159), which has that cancelled, and is watched for sounds. On
 * Android two recordings at once get in each other's way, so there it's left as it is, as in the
 * browsers that take no track. */
export class BrowserRecognizer implements Recognizer {
  private readonly events: RecognizerEvents
  private language: Language = 'en'
  /** The language of the recognition that runs. */
  private heardIn: Language = 'en'
  private wanted = false
  private current: BrowserRecognition | null = null
  private interim = ''
  private shortRuns = 0
  private retry: number | undefined
  private stopped: (() => void)[] = []
  private speaks = false
  /** Whether it takes a track; null until it was tried. */
  private takesTrack: boolean | null = null
  /** The microphone it's given, while the page speaks from time to time. */
  private microphone: Microphone | null = null
  private opening = false
  /** The microphone, or giving it, failed: it records by itself until it's started again. */
  private noTrack = false

  constructor(events: RecognizerEvents) {
    this.events = events
  }

  speakOver = (speaks: boolean) => {
    if (speaks === this.speaks) return
    this.speaks = speaks
    // It goes on with the page's microphone, or without it, but doesn't cut a word in two for that.
    if (this.current && !this.interim && this.canGiveTrack() !== (this.microphone !== null)) this.current.stop()
  }

  /** It records by itself, and can't tell voices apart. */
  hearEveryone = () => {}
  expect = () => {}

  private canGiveTrack = () => this.speaks && !this.noTrack && this.takesTrack !== false && !isAndroid()

  start = (language: Language) => {
    const same = this.language === language
    this.language = language
    this.wanted = true
    this.shortRuns = 0
    this.noTrack = false
    if (!this.current) this.run()
    // It goes on in the new language once it ended with what was said in the old one.
    else if (!same) this.current.stop()
  }

  stop = () => {
    this.wanted = false
    this.clearRetry()
    if (!this.current) return Promise.resolve()
    const ended = new Promise<void>((resolve) => this.stopped.push(resolve))
    this.current.stop()
    const timer = window.setTimeout(this.abort, STOP_MS)
    return ended.finally(() => window.clearTimeout(timer))
  }

  abort = () => {
    this.wanted = false
    this.clearRetry()
    const current = this.current
    if (!current) return
    this.ended(current)
    current.abort()
  }

  private clearRetry() {
    window.clearTimeout(this.retry)
    document.removeEventListener('visibilitychange', this.onVisible)
  }

  private onVisible = () => {
    if (document.visibilityState !== 'visible') return
    this.clearRetry()
    this.run()
  }

  private run() {
    const Recognition = browserRecognition()
    if (!Recognition) return this.fail('no-service')
    if (this.opening) return
    const gives = this.canGiveTrack()
    if (!gives) this.closeMicrophone()
    else if (this.takesTrack && !this.microphone) return void this.openMicrophone()
    const recognition = new Recognition()
    this.current = recognition
    const began = performance.now()
    let heard = false
    /** How many of the results were final and are passed on. */
    let done = 0
    this.heardIn = this.language
    recognition.lang = LOCALES[this.language]
    // Android's Chrome repeats what it already gave when it's continuous. A phrase at a time, started
    // again after each, works there.
    recognition.continuous = !isAndroid()
    recognition.interimResults = true
    recognition.onstart = () => {
      if (this.current === recognition) this.events.onListening(true)
    }
    recognition.onspeechstart = () => {
      if (this.current === recognition) this.events.onSpeech(true)
    }
    recognition.onspeechend = () => {
      if (this.current === recognition) this.events.onSpeech(false)
    }
    recognition.onresult = ({ results }) => {
      if (this.current !== recognition) return
      heard = true
      let interim = ''
      for (let i = done; i < results.length; i++) {
        const text = results[i][0].transcript
        // A final one after one that isn't waits for it, so the phrases stay in order.
        if (!results[i].isFinal || i > done) {
          interim += text
          continue
        }
        done = i + 1
        this.phrase(text)
      }
      this.setInterim(interim.trim())
    }
    recognition.onerror = ({ error }) => {
      const problem = PROBLEMS[error]
      // It may work without the track.
      if (this.current === recognition && error === 'audio-capture' && this.microphone) {
        this.noTrack = true
        return
      }
      if (this.current === recognition && problem && this.wanted) this.fail(problem)
    }
    recognition.onend = () => {
      if (this.current !== recognition) return
      this.ended(recognition)
      if (!this.wanted) return
      const short = !heard && performance.now() - began < SHORT_MS
      this.shortRuns = short ? this.shortRuns + 1 : 0
      // In the background a phone doesn't let it listen: it goes on once the page shows again.
      if (short && document.visibilityState !== 'visible') {
        document.addEventListener('visibilitychange', this.onVisible)
      } else if (this.shortRuns >= MAX_SHORT_RUNS) {
        this.fail('no-service')
      } else if (short) {
        this.retry = window.setTimeout(() => this.run(), RETRY_MIN_MS * 2 ** (this.shortRuns - 1))
      } else {
        this.run()
      }
    }
    try {
      if (gives && this.takesTrack === null) {
        // One that doesn't know tracks takes no notice, and just starts.
        try {
          recognition.start({} as MediaStreamTrack)
          this.takesTrack = false
        } catch (err) {
          if (!(err instanceof TypeError)) throw err
          this.takesTrack = true
          this.current = null
          this.run()
        }
      } else if (this.microphone) {
        recognition.start(this.microphone.track)
      } else {
        recognition.start()
      }
    } catch {
      this.ended(recognition)
      this.fail('no-service')
    }
  }

  private async openMicrophone() {
    this.opening = true
    let microphone: Microphone | null = null
    try {
      const onLost = () => {
        if (this.microphone !== microphone) return
        this.closeMicrophone()
        // It goes on with another one, or says that there's none.
        this.current?.stop()
      }
      microphone = await openMicrophone((sound) => this.events.onSound(sound), onLost)
      this.microphone = microphone
    } catch {
      // It says why by itself.
      this.noTrack = true
    }
    this.opening = false
    if (this.wanted) this.run()
    else {
      this.closeMicrophone()
      for (const resolve of this.stopped.splice(0)) resolve()
    }
  }

  private closeMicrophone() {
    this.microphone?.close()
    this.microphone = null
  }

  private phrase(text: string) {
    const phrase = text.trim()
    if (phrase) this.events.onPhrase(phrase, this.heardIn)
  }

  private setInterim(text: string) {
    if (text === this.interim) return
    this.interim = text
    this.events.onInterim(text)
  }

  /** The recognition is over: what it was still unsure of is all there'll be of it. */
  private ended(recognition: BrowserRecognition) {
    if (this.current !== recognition) return
    this.current = null
    const rest = this.interim
    this.phrase(rest)
    this.setInterim('')
    this.events.onListening(false)
    if (!this.wanted) this.closeMicrophone()
    for (const resolve of this.stopped.splice(0)) resolve()
  }

  private fail(problem: Problem) {
    this.wanted = false
    this.clearRetry()
    this.closeMicrophone()
    this.events.onListening(false)
    this.events.onProblem(problem)
  }
}
