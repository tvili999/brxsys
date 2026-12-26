import { expect, it } from 'vitest'
import { languageOf, sentencesOf } from './sentences'

const reply = 'Rendben, importálja a jegyzeteket. A képeket is, pl. Az ikonokat a `notes.md` fájlból?\n- Mi legyen a 3.5-ös verzióval?\n- **Várjon** a wikire'
const sentences = [
  'Rendben, importálja a jegyzeteket.',
  'A képeket is, pl. Az ikonokat a notes.md fájlból?',
  'Mi legyen a 3.5-ös verzióval?',
  'Várjon a wikire',
]

it('finds the sentences and the questions', () => {
  expect(sentencesOf(reply, true)).toEqual(sentences)
  expect(sentencesOf('', true)).toEqual([])
  expect(sentencesOf('- \n…\nHi! :)\n', true)).toEqual(['Hi!'])
  expect(sentencesOf('See [the page](https://example.com/a.b) now. Ok?', true)).toEqual(['See the page now.', 'Ok?'])
})

it('gives a sentence as soon as it’s over, and never another one for it', () => {
  const long = `${'word '.repeat(100)}end. ${'x'.repeat(900)} Done. ok`
  for (const text of [reply, long]) {
    const all = sentencesOf(text, true)
    for (let length = 0; length <= text.length; length++) {
      const sofar = sentencesOf(text.slice(0, length), false)
      expect(sofar).toEqual(all.slice(0, sofar.length))
    }
  }
  expect(sentencesOf('One. Two', false)).toEqual(['One.'])
  expect(sentencesOf('One.', false)).toEqual([])
  expect(sentencesOf(long, true).every((sentence) => sentence.length <= 400)).toBe(true)
})

it('tells the languages apart', () => {
  expect(languageOf('Rendben, a login page-et javítja.', 'en')).toBe('hu')
  expect(languageOf('Mit csináljon a hibás sorokkal?', 'en')).toBe('hu')
  expect(languageOf('Fix the login page and tell Zoltán.', 'hu')).toBe('en')
  expect(languageOf('Should it wait for the wiki?', 'hu')).toBe('en')
  expect(languageOf('OK.', 'hu')).toBe('hu')
  expect(languageOf('OK.', 'en')).toBe('en')
})
