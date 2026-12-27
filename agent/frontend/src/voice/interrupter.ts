import { lengthOf, Noise } from './noise'
import { compare, ECHO_MS, mayBeOwn, type Heard } from './own'
import type { Speaker } from './speaker'

/** How long after the last sign of the user it goes on, in ms. */
const WAIT_MS = 1_000
/** How long it waits for the text of what's said, in ms: longer than a phrase gets, some 15 s. */
const MAX_PENDING_MS = 20_000
/** Sooner after the first sound its text can't have come, in ms: that's of an earlier one. */
const SOON_MS = 500
/** How long a sound alone is such a sign, in ms: a noise that stays doesn't silence it. */
const MAX_NOISE_MS = 3_000
/** So many words in a row that aren't its own are the user's, while it speaks and once it paused. */
const WORDS_OVER = 3
const WORDS_PAUSED = 2
/** So many pauses for nothing in a row, and it takes the sounds for its own voice. */
const MAX_VAIN = 3
/** Then it's silent for so long between its sentences, in ms: someone heard in the second half of
 * that isn't itself. */
const GAP_MS = ECHO_MS + 100
/** Speaking for so long without a sound in the microphone, it isn't heard there, in ms. */
const UNHEARD_MS = 1_000
/** And for so long, the pauses before weren't for its own voice. */
const WELL_UNHEARD_MS = 5_000

/** What was heard while it spoke, or right after. */
export type Verdict = {
  /** It's the user who talks. */
  users: boolean
  /** What of it is theirs, or may be. */
  text: string
  /** It has too few words to tell, but may be theirs, with the ones that follow: `sure` when it isn't its
   * own voice, so also when it goes on meanwhile. */
  maybe: 'sure' | 'paused' | null
}

/** Lets the user talk over the spoken answer: pauses it at the first sound, tells by the words whether
 * that was the user, and lets it go on when it wasn't. */
export class Interrupter {
  private readonly speaker: Speaker
  /** It paused, or goes on, or was cut off meanwhile. */
  private readonly onPaused: (paused: boolean) => void
  private noise = new Noise()
  /** When there was a sound last. */
  private lastLoud = 0
  /** It pauses at sounds: not where it keeps hearing itself. */
  private pausing = true
  private vain = 0
  /** For how long it spoke without being heard in the microphone, in ms. */
  private unheard = 0
  /** When a sound began last, and whether it wasn't its own voice for sure. */
  private began = { at: 0, clear: false }
  private pausedAt: number | null = null
  /** The user's words cut it off. */
  private interrupted = false
  private timer: number | undefined
  private pending = false
  /** What was understood during the pause: the phrases, and the one being said. */
  private phrases: string[] = []
  private interim = ''
  /** Words that weren't its own came, but too few. */
  private unsure = false
  /** How many of those the last phrase ended with. */
  private tail = 0

  constructor(speaker: Speaker, onPaused: (paused: boolean) => void) {
    this.speaker = speaker
    this.onPaused = onPaused
  }

  /** Another answer begins to be read. */
  begin() {
    this.unheard = 0
    this.interrupted = false
    this.forget()
  }

  /** Other loudspeakers or another microphone: it may work with those. */
  reset() {
    this.pausing = true
    this.vain = 0
    this.noise = new Noise()
  }

  /** The next piece of what the microphone hears. */
  hear(sound: Int16Array) {
    const loud = this.noise.add(sound, this.speaker.sounding)
    if (loud) this.lastLoud = Date.now()
    if (this.pausedAt !== null) {
      if (loud && Date.now() - this.pausedAt < MAX_NOISE_MS) this.wait()
    } else if (this.speaker.sounding) {
      if (loud) return this.onset(this.pausing)
      this.unheard += lengthOf(sound)
      if (this.unheard >= WELL_UNHEARD_MS) this.vain = 0
    }
  }

  /** A sentence is over. Where it hears itself, that's when the user is heard who talks over it: a
   * recognizer may give no text of them as long as the voices go on. */
  async between() {
    if (this.pausing) return
    await new Promise((resolve) => window.setTimeout(resolve, GAP_MS))
    if (Date.now() - this.lastLoud < GAP_MS / 2) this.onset(true)
  }

  /** Someone began to speak, by the recognizer: whether it may be its own voice, or a noise that it
   * paused for. Then only the words tell. */
  speech(at: number, sure: boolean): boolean {
    if (this.pausedAt !== null) return true
    if (!mayBeOwn(this.speaker.heard, at)) return false
    if (sure && this.speaker.audible) this.onset(this.pausing)
    return true
  }

  /** There's speech whose text is still to come. */
  setPending(pending: boolean) {
    this.pending = pending
    if (this.pausedAt === null) return
    // All that sounded is understood, and it was its own voice or a noise.
    if (!pending && !this.unsure && Date.now() - this.pausedAt > SOON_MS) this.goOn()
    else this.wait()
  }

  /** Whose words were heard, if it may have spoken then; null if not, as they're the user's then. */
  judge(heard: Heard, final: boolean): Verdict | null {
    const compared = compare(heard, this.speaker.heard)
    if (compared.alone && this.pausedAt === null) return null
    if (final) {
      if (heard.text) this.phrases.push(heard.text)
      this.interim = ''
    } else {
      this.interim = heard.text
    }
    const { run, lead, tail, stop } = compared
    const clear = this.isClear(heard)
    // Said in two phrases, it's in a row too.
    const words = Math.max(run, lead > 0 ? this.tail + lead : 0)
    const needed = this.needed(heard, clear)
    const users = stop || words >= needed
    // With fewer words than that, what still needs more is its own voice, misheard.
    const maybe = users || run === 0 ? null : clear ? 'sure' : needed < WORDS_OVER ? 'paused' : null
    if (final) this.tail = maybe ? tail : 0
    if (run > 0) {
      this.unsure = true
      this.wait()
    }
    if (users) {
      this.interrupted = true
      this.vain = 0
    }
    return { users, text: clear ? heard.text : compared.text, maybe }
  }

  /** The pause is over, one way or the other: what was heard in it. */
  end(): string {
    const heard = [...this.phrases, this.interim].filter(Boolean).join(' ')
    window.clearTimeout(this.timer)
    this.pausedAt = null
    this.forget()
    this.onPaused(false)
    return heard
  }

  private forget() {
    this.phrases = []
    this.interim = ''
    this.unsure = false
    this.tail = 0
  }

  private needed({ end }: Heard, clear: boolean): number {
    if (this.interrupted) return 1
    const last = this.speaker.heard.at(-1)
    if (this.speaker.sounding || !last) return WORDS_OVER
    // Nothing is left to interrupt: it's an answer, as short as it may be.
    if (clear) return this.speaker.audible ? WORDS_PAUSED : 1
    // Without words from after it fell silent, it may be its own voice, misheard.
    return end > (last.to ?? 0) + ECHO_MS ? WORDS_PAUSED : WORDS_OVER
  }

  /** The microphone doesn't hear its voice, by how quiet it was before this came. */
  private isClear({ start }: Heard) {
    return this.began.at >= start - WAIT_MS ? this.began.clear : this.unheard >= UNHEARD_MS
  }

  /** A sound began, for which it pauses or not. */
  private onset(pauses: boolean) {
    const now = Date.now()
    if (this.pausedAt !== null) return
    // Not anew for the same sound.
    if (now - this.began.at >= WAIT_MS) {
      this.began = { at: now, clear: this.unheard >= UNHEARD_MS }
      this.unheard = 0
    }
    if (!pauses || !this.speaker.pause()) return
    this.pausedAt = now
    this.forget()
    this.onPaused(true)
    this.wait()
  }

  /** Goes on in a while, if nothing more comes until then. */
  private wait() {
    if (this.pausedAt === null) return
    window.clearTimeout(this.timer)
    this.timer = window.setTimeout(() => this.goOn(), this.pending ? MAX_PENDING_MS : WAIT_MS)
  }

  private goOn() {
    this.vain += 1
    if (this.vain >= MAX_VAIN) this.pausing = false
    this.speaker.resume()
  }
}
