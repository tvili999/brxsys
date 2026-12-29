import { describe, expect, it } from 'vitest'
import { hearInterim, hearPhrase, hearSpeech, timingOf, type Hearing } from './hearing'

describe('a phrase being heard', () => {
  it('is timed back from its final text', () => {
    let hearing: Hearing = hearSpeech(null, true, 1_000)
    hearing = hearInterim(hearing, 'im', 1_500)
    hearing = hearInterim(hearing, 'import', 2_000)
    hearing = hearSpeech(hearing, false, 3_000)
    expect(timingOf(hearing, 3_400, 9_400)).toEqual({
      waited: 6_000,
      speech_start: 2_400,
      speech_end: 400,
      interims: [
        { before: 1_900, text: 'im' },
        { before: 1_400, text: 'import' },
      ],
      left_out: 0,
    })
  })

  it('takes no start or end the recognizer didn’t tell', () => {
    const heard = hearInterim(null, 'im', 1_500)
    expect(timingOf(heard, 2_000, 2_000)).toMatchObject({ speech_start: null, speech_end: null })
    expect(hearSpeech(heard, true, 1_600).speechStart).toBeNull()
  })

  it('starts anew after a noise, and goes on after a pause', () => {
    const noise = hearSpeech(hearSpeech(null, true, 0), false, 100)
    expect(hearSpeech(noise, true, 5_000)).toMatchObject({ speechStart: 5_000, speechEnd: null, key: noise.key })
    const pause = hearSpeech(hearInterim(hearSpeech(null, true, 0), 'im', 50), false, 100)
    expect(hearSpeech(pause, true, 900)).toMatchObject({ speechStart: 0, speechEnd: null })
  })

  it('keeps the first and the last of many interim texts, within a limit', () => {
    let hearing: Hearing | null = null
    for (let n = 1; n <= 1_000; n++) hearing = hearInterim(hearing, 'word '.repeat(n), n)
    const { interims, leftOut } = hearing!
    expect(interims.length + leftOut).toBe(1_000)
    expect(interims.at(0)?.at).toBe(1)
    expect(interims.at(-1)?.at).toBe(1_000)
    expect(interims.reduce((sum, { text }) => sum + text.length, 0)).toBeLessThanOrEqual(15_000)
  })

  it('takes the times the recognizer tells, also when the next phrase began meanwhile', () => {
    const first = hearSpeech(hearSpeech(null, true, 1_000), false, 2_000)
    const { phrase, next } = hearPhrase(first, { start: 1_010, end: 1_990, took: 400.4, last: true })
    expect(phrase.key).toBe(first.key)
    expect(timingOf(phrase, 2_900, 2_900)).toMatchObject({ speech_start: 1_890, speech_end: 910, took: 400 })
    expect(next).toBeNull()

    const second = hearSpeech(first, true, 2_500)
    const late = hearPhrase(second, { start: 1_000, end: 2_000, took: 400, last: true })
    expect(late.next).toBe(second)
    expect(late.phrase).toMatchObject({ speechStart: 1_000, speechEnd: 2_000 })
    expect(late.phrase.key).not.toBe(second.key)
  })

  it('goes on with the same speech after a cut', () => {
    const { next } = hearPhrase(hearSpeech(null, true, 1_000), { start: 1_000, end: 9_000, took: 400, last: false })
    expect(next).toMatchObject({ speechStart: 9_000, speechEnd: null })
  })

  it('never gives a negative time', () => {
    expect(timingOf(hearSpeech(null, true, 5_000), 4_000, 3_000)).toMatchObject({ waited: 0, speech_start: 0 })
  })
})
