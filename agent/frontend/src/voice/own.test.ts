import { expect, it } from 'vitest'
import { Noise } from './noise'
import { compare, mayBeOwn, type Sound } from './own'

const said = (text: string, from: number, to: number | null): Sound => ({ text, from, to })
const heard = (text: string, start: number, end: number) => ({ text, start, end, exact: true })
/** Compares what's heard all through a sentence that still goes on. */
const over = (sentence: string, text: string) => compare(heard(text, 100, 3_000), [said(sentence, 0, null)])

it('knows its own words, also misheard and written differently', () => {
  const own = [
    ['Should it wait for the wiki package?', 'should it wait for the wicky packages'],
    ['Várjon a wiki csomagra?', 'Várjon a viki csomagra!'],
    ['Use version 3.5 of notes.md in 2024.', 'use version three point five of notes md in twenty twenty four'],
    ['A 24 képet 2025-ben?', 'A huszonnégy képet kétezerhuszonötben'],
    ['Keep all three.', 'keep all 3'],
    ['Don’t open the login page.', "don't open the login pages"],
  ]
  for (const [sentence, text] of own) expect(over(sentence, text)).toMatchObject({ run: 0, text: '', stop: false })
})

it('finds the user’s words among them', () => {
  const sentence = 'Should it wait for the wiki package?'
  expect(over(sentence, 'wait for the wiki no begin right now')).toMatchObject({ text: 'no begin right now', run: 4, lead: 0, tail: 4 })
  expect(over(sentence, 'Leave those pictures out, wiki package.')).toMatchObject({ text: 'Leave those pictures out,' })
  // Those of theirs that it says too stay, unless they're in the same order.
  expect(over(sentence, 'Package it for nobody until Monday')).toMatchObject({ text: 'Package it for nobody until Monday' })
  expect(over(sentence, 'Begin with the pictures, right now.')).toMatchObject({ text: 'Begin with the pictures, right now.' })
})

it('takes one word to stop, unless it says that itself', () => {
  expect(over('Bring the images too?', 'Stop!')).toMatchObject({ stop: true, text: 'Stop!' })
  expect(over('A képeket is hozza át?', 'várj')).toMatchObject({ stop: true, text: 'várj' })
  expect(over('Should it wait for the wiki?', 'wait')).toMatchObject({ stop: false, text: '' })
  expect(over('Várjon a wikire?', 'várj')).toMatchObject({ stop: false })
  // Misheard, it may still sound like it.
  expect(over('The next step?', 'stop')).toMatchObject({ stop: true, text: 'stop' })
})

it('takes what was said after it fell silent for the user’s, whatever the words', () => {
  const sentence = said('Bring the images too?', 0, 1_000)
  expect(compare(heard('bring the images', 1_200, 2_000), [sentence])).toMatchObject({ alone: true, run: 3, text: 'bring the images' })
  expect(compare(heard('bring the images', 200, 1_200), [sentence])).toMatchObject({ run: 0, text: '' })
  // Another voice went on in the same phrase, but wasn't understood.
  expect(compare(heard('bring the images too', 200, 9_000), [sentence])).toMatchObject({ run: 0, text: '' })
  const answer = compare(heard('yes please bring all the images over to it', 700, 4_000), [sentence])
  expect(answer).toMatchObject({ text: 'yes please bring all the images over to it' })
  expect(mayBeOwn([sentence], 1_100)).toBe(true)
  expect(mayBeOwn([sentence], 1_200)).toBe(false)
  expect(mayBeOwn([sentence], -400)).toBe(false)
})

it('hears sounds over the noise of the room, but no clicks', () => {
  const noise = new Noise()
  const hear = (level: number, ms: number) => {
    let loud = false
    for (let at = 0; at < ms; at += 40) loud = noise.add(new Int16Array(640).fill(level * 32_767))
    return loud
  }
  expect(hear(0.003, 2_000)).toBe(false)
  expect(hear(0.3, 40)).toBe(false)
  expect(hear(0.003, 200)).toBe(false)
  expect(hear(0.1, 160)).toBe(true)
  expect(hear(0.003, 200)).toBe(false)
  // A fan that stays on is the room soon.
  expect(hear(0.05, 200)).toBe(true)
  expect(hear(0.05, 15_000)).toBe(false)
  expect(hear(0.3, 160)).toBe(true)
})
