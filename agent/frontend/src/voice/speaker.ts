import { api, type VoiceChoice, type VoiceCut } from '../api'
import type { Language } from './recognition'
import { languageOf, sentencesOf } from './sentences'
import { browserClip, Player, type Clip } from './sound'

/** How long after the last sound it may still be heard, from the loudspeakers and the room, in ms. */
const ECHO_MS = 400

/** An answer that's read aloud, as the events tell it. Times are as `Date.now()`. */
export type SpeakingStart = { key: string; call: number; language: Language; voice: VoiceChoice | null; at: number }
export type SpeakingEnd = { key: string; text: string; by?: VoiceCut; error?: string; at: number }

export type SpeakerEvents = {
  /** It's about to be heard: resolves once nothing it says could be taken for the user's words. */
  onHush: () => Promise<void>
  /** It isn't heard any more. */
  onQuiet: () => void
  onStart: (start: SpeakingStart) => void
  onEnd: (end: SpeakingEnd) => void
  /** Why it stays silent; null once it speaks again. */
  onProblem: (problem: string | null) => void
}

type Sentence = { text: string; language: Language; clip?: Promise<Clip> }

/** The answer that's read. */
type Reading = {
  key: string
  call: number
  /** The language when the text doesn't tell. */
  otherwise: Language
  voices: Promise<Record<Language, VoiceChoice | null>>
  /** What's still to be read, and how many sentences were found in all. */
  queue: Sentence[]
  found: number
  /** All of the text came. */
  done: boolean
  running: boolean
  /** What was read, once anything was. */
  spoken: string[]
  /** Aborted, it's silent at once, and nothing more of it is read. */
  control: AbortController
}

/** Reads the answers aloud, a sentence at a time as they come. Text never waits for it. */
export class Speaker {
  private readonly events: SpeakerEvents
  private readonly player = new Player()
  private reading: Reading | null = null
  /** The user's words can't be told from its own now: from `onHush` until `onQuiet`. */
  private hushed = false
  private quietTimer: number | undefined
  /** When it was heard last. */
  private lastSound = 0

  constructor(events: SpeakerEvents) {
    this.events = events
  }

  /** It will speak: best called in a click, which lets it. */
  unlock() {
    try {
      this.player.unlock()
    } catch {
      // Without audio, it's said once there's something to play.
    }
  }

  /** Whether it can be heard now. */
  get audible() {
    return this.reading !== null && this.reading.running && this.reading.spoken.length > 0
  }

  /** The answer of this call is to be read. */
  begin(call: number, otherwise: Language) {
    this.cut('next')
    const voices = api.voice.preferences().then(({ voices }) => voices)
    // It's told when a sentence needs it.
    voices.catch(() => {})
    this.reading = {
      key: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`,
      call,
      otherwise,
      voices,
      queue: [],
      found: 0,
      done: false,
      running: false,
      spoken: [],
      control: new AbortController(),
    }
  }

  /** The text of the answer so far, or, with `done`, all of it. */
  write(call: number, text: string, done: boolean) {
    const { reading } = this
    if (reading?.call !== call) return
    const sentences = sentencesOf(text, done)
    for (let at = reading.found; at < sentences.length; at++) {
      const before = sentences.slice(0, at + 1).join(' ')
      reading.queue.push({ text: sentences[at], language: languageOf(before, reading.otherwise) })
    }
    reading.found = Math.max(reading.found, sentences.length)
    reading.done = done
    if (reading.running) {
      if (this.audible) this.prepareNext(reading)
    } else if (reading.queue.length > 0) void this.read(reading)
    else if (done) this.finish(reading)
  }

  /** Falls silent at once, and leaves the rest of the answer. */
  cut(by: VoiceCut, error?: string) {
    const { reading } = this
    if (!reading) return
    if (this.audible) this.lastSound = Date.now()
    this.reading = null
    reading.control.abort()
    if (reading.spoken.length > 0) this.events.onEnd(this.endOf(reading, by, error))
    this.quietSoon()
  }

  /** Falls silent for good, or until it's to speak again. */
  close() {
    this.cut('left')
    window.clearTimeout(this.quietTimer)
    this.hushed = false
    this.player.close()
  }

  private endOf({ key, spoken }: Reading, by?: VoiceCut, error?: string): SpeakingEnd {
    return { key, text: spoken.join(' '), by, error, at: by ? Date.now() : this.lastSound }
  }

  private finish(reading: Reading) {
    this.reading = null
    if (reading.spoken.length > 0) this.events.onEnd(this.endOf(reading))
  }

  private async read(reading: Reading) {
    const { signal } = reading.control
    reading.running = true
    window.clearTimeout(this.quietTimer)
    try {
      for (let sentence = reading.queue[0]; sentence; sentence = reading.queue[0]) {
        const clip = await this.prepare(reading, sentence)
        const voice = (await reading.voices)[sentence.language]
        if (signal.aborted) return
        this.hushed = true
        await this.events.onHush()
        if (signal.aborted) return
        reading.queue.shift()
        reading.spoken.push(sentence.text)
        if (reading.spoken.length === 1) {
          const { key, call } = reading
          this.events.onProblem(null)
          this.events.onStart({ key, call, language: sentence.language, voice, at: Date.now() })
        }
        const heard = clip.play(signal)
        this.prepareNext(reading)
        await heard
        if (signal.aborted) return
        this.lastSound = Date.now()
      }
    } catch (err) {
      if (signal.aborted) return
      const message = err instanceof Error ? err.message : String(err)
      this.cut('failed', message)
      this.events.onProblem(message)
      return
    }
    reading.running = false
    if (reading.done) this.finish(reading)
    this.quietSoon()
  }

  /** Makes the sound of a sentence, once. */
  private prepare({ voices, control }: Reading, sentence: Sentence): Promise<Clip> {
    if (!sentence.clip) {
      const { text, language } = sentence
      sentence.clip = voices.then((voices) =>
        voices[language] ? this.player.clip(text, language, control.signal) : browserClip(text, language),
      )
      // It's told when its turn comes.
      sentence.clip.catch(() => {})
    }
    return sentence.clip
  }

  /** While one is heard, the next is made: there's no gap between them then. */
  private prepareNext(reading: Reading) {
    const [next] = reading.queue
    if (next) void this.prepare(reading, next)
  }

  /** Lets the user be heard again once the last sound died away. */
  private quietSoon() {
    if (!this.hushed) return
    window.clearTimeout(this.quietTimer)
    const quiet = () => {
      this.hushed = false
      this.events.onQuiet()
    }
    this.quietTimer = window.setTimeout(quiet, Math.max(0, this.lastSound + ECHO_MS - Date.now()))
  }
}
