import type { VoiceTiming } from '../api'
import type { PhraseTimes } from './recognition'

/** How a phrase is heard while it's said: what the recognizer told and when, as `Date.now()`. */
export type Hearing = {
  /** The phrase's id, unique in its session. */
  key: string
  /** When the user started and stopped speaking; null when the recognizer didn't tell. */
  speechStart: number | null
  speechEnd: number | null
  /** How long recognizing it took, in ms, when the recognizer told. */
  took?: number
  interims: { at: number; text: string }[]
  /** How many more interim texts came than are kept. */
  leftOut: number
}

/** How much is kept of the interim texts of a phrase (each has the ones before it in it), so that it
 * still goes out when the page closes: the browser lets it send 64 KiB then. */
const MAX_INTERIMS = 100
const MAX_INTERIM_CHARS = 15_000

/** (`crypto.randomUUID` needs HTTPS.) */
export const newKey = () => `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`

const nothing = (): Hearing => ({ key: newKey(), speechStart: null, speechEnd: null, interims: [], leftOut: 0 })

/** The user started or stopped speaking (null: neither is known). */
export function hearSpeech(hearing: Hearing | null, speaking: boolean | null, at: number): Hearing {
  const heard = hearing ?? nothing()
  if (speaking === null) return heard
  if (!speaking) return { ...heard, speechEnd: at }
  // Told only once there's text, it isn't when the phrase started; and when it started before without
  // any text coming of it, such as a noise, the phrase starts now.
  const started = heard.interims.length > 0 ? heard.speechStart : at
  return { ...heard, speechStart: started, speechEnd: null }
}

/** What's known of a phrase whose recognizer told its times, and of the one that's heard now: another
 * one may have begun meanwhile, or the same speech goes on after a cut. */
export function hearPhrase(hearing: Hearing | null, { start, end, took, last }: PhraseTimes): { phrase: Hearing; next: Hearing | null } {
  const began = hearing?.speechStart ?? null
  // What's heard now started after this phrase.
  const later = began !== null && began >= end
  const phrase = { ...((!later && hearing) || nothing()), speechStart: start, speechEnd: end, took }
  if (later) return { phrase, next: hearing }
  if (last) return { phrase, next: null }
  const ended = hearing?.speechEnd ?? null
  return { phrase, next: { ...nothing(), speechStart: end, speechEnd: ended !== null && ended > end ? ended : null } }
}

export function hearInterim(hearing: Hearing | null, text: string, at: number): Hearing {
  const heard = hearing ?? nothing()
  let interims = [...heard.interims, { at, text }]
  // The first and the last stay, and every other one between them.
  while (interims.length > 2 && (interims.length > MAX_INTERIMS || length(interims) > MAX_INTERIM_CHARS)) {
    const last = interims.length - 1
    interims = interims.filter((_, index) => index % 2 === 0 || index === last)
  }
  return { ...heard, interims, leftOut: heard.leftOut + heard.interims.length + 1 - interims.length }
}

const length = (interims: Hearing['interims']) => interims.reduce((sum, { text }) => sum + text.length, 0)

/** What's kept of it with a phrase whose final text came at `final`, sent at `now`. */
export function timingOf(hearing: Hearing, final: number, now: number): VoiceTiming {
  // The clock may have been set back meanwhile.
  const before = (at: number) => Math.max(0, Math.round(final - at))
  const { speechStart, speechEnd, took, interims, leftOut } = hearing
  return {
    waited: Math.max(0, Math.round(now - final)),
    speech_start: speechStart === null ? null : before(speechStart),
    speech_end: speechEnd === null ? null : before(speechEnd),
    ...(took !== undefined && { took: Math.round(took) }),
    interims: interims.map(({ at, text }) => ({ before: before(at), text })),
    left_out: leftOut,
  }
}
