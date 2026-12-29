import { api, type VoiceChoice, type VoiceCut } from '../api'
import { ECHO_MS, type Sound } from './own'
import type { Language } from './recognition'
import { languageOf, sentencesOf } from './sentences'
import { browserClip, Player, type Clip } from './sound'

/** An answer that's read aloud, as the events tell it. Times are as `Date.now()`. */
export type SpeakingStart = { key: string; call: number; language: Language; voice: VoiceChoice | null; at: number }
export type SpeakingEnd = { key: string; text: string; by?: VoiceCut; error?: string; at: number }
/** One of its pauses, by its number, from 1 on: it went on after it, unless `by` says what cut it off. */
export type SpeakingPause = { key: string; number: number; ms: number; by?: VoiceCut; at: number }

export type SpeakerEvents = {
  /** It's about to be heard, once this resolves. */
  onHush: () => Promise<void>
  /** It isn't heard any more. */
  onQuiet: () => void
  onStart: (start: SpeakingStart) => void
  /** A sentence is over: the next one begins once this resolves. */
  onBetween: () => Promise<void>
  /** A pause is over. */
  onPause: (pause: SpeakingPause) => void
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
  /** Aborted, what plays now is silent at once, but goes on later. */
  part: AbortController | null
  pauses: number
  pause: { from: number; over: Promise<void>; end: () => void } | null
}

/** How long what was heard is remembered, in ms: its text may come back from the microphone late. */
const REMEMBERED_MS = 60_000

/** Reads the answers aloud, a sentence at a time as they come. Text never waits for it. */
export class Speaker {
  private readonly events: SpeakerEvents
  private readonly player = new Player()
  private reading: Reading | null = null
  /** From `onHush` until `onQuiet`. */
  private hushed = false
  private quietTimer: number | undefined
  /** When it was heard last. */
  private lastSound = 0
  private sounds: Sound[] = []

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

  /** What was heard of it lately, and when. */
  get heard(): readonly Sound[] {
    return this.sounds
  }

  /** Whether a sentence sounds at this moment. */
  get sounding() {
    return this.sounds.at(-1)?.to === null
  }

  /** Falls silent at once, until `resume`. Whether it does: there may be nothing to pause. */
  pause(): boolean {
    const { reading } = this
    if (!reading || !this.audible || reading.pause) return false
    let end = () => {}
    const over = new Promise<void>((resolve) => (end = resolve))
    reading.pauses += 1
    reading.pause = { from: Date.now(), over, end }
    reading.part?.abort()
    this.silent()
    return true
  }

  /** Goes on from where it paused. */
  resume() {
    if (this.reading) this.endPause(this.reading)
  }

  private endPause(reading: Reading, by?: VoiceCut) {
    const { key, pause, pauses: number } = reading
    if (!pause) return
    reading.pause = null
    const at = Date.now()
    this.events.onPause({ key, number, ms: at - pause.from, by, at })
    pause.end()
  }

  /** What sounded doesn't any more. */
  private silent() {
    const last = this.sounds.at(-1)
    if (!last || last.to !== null) return
    this.lastSound = last.to = Date.now()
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
      part: null,
      pauses: 0,
      pause: null,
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
    this.reading = null
    reading.control.abort()
    reading.part?.abort()
    this.silent()
    this.endPause(reading, by)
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
        await reading.pause?.over
        if (signal.aborted) return
        reading.queue.shift()
        reading.spoken.push(sentence.text)
        if (reading.spoken.length === 1) {
          const { key, call } = reading
          this.events.onProblem(null)
          this.events.onStart({ key, call, language: sentence.language, voice, at: Date.now() })
        }
        const heard = this.play(reading, clip, sentence.text)
        this.prepareNext(reading)
        await heard
        if (signal.aborted) return
        if (reading.queue.length > 0) await this.events.onBetween()
        if (signal.aborted) return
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

  /** Plays a sentence to its end, over its pauses, unless it's cut off. */
  private async play(reading: Reading, clip: Clip, text: string) {
    for (;;) {
      const { signal } = (reading.part = new AbortController())
      await clip.play(signal, () => {
        const from = Date.now()
        this.sounds = [...this.sounds.filter(({ to }) => to !== null && from - to < REMEMBERED_MS), { text, from, to: null }]
      })
      // Paused or cut off, that's noted already, and another one may sound by now.
      if (!signal.aborted) return this.silent()
      await reading.pause?.over
      if (reading.control.signal.aborted) return
    }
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

  /** Tells that it's quiet once the last sound died away. */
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
