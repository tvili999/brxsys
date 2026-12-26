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

const markdown = [
  '1. First item. 2. Second item.',
  '1. Bring the images.\n2) Then wait.\n**3.** Done? A. Yes. B. No.',
  'Run this:\n```sh\nnpm i. Now\n~~~\n```\nThen wait.\n> ~~~~\n> code. More\n> ~~~\n> ~~~~\nOk.',
  '```npm i``` runs. It works.',
  '| Name | Size |\n|---|:-:|\n| Notes. | 3 |\n| Images | |',
  '> A quote. Next.\n>> - Nested',
]

it('leaves out what Markdown adds', () => {
  expect(markdown.map((text) => sentencesOf(text, true))).toEqual([
    ['1. First item.', '2. Second item.'],
    ['1. Bring the images.', '2) Then wait.', '3. Done?', 'A. Yes.', 'B. No.'],
    ['Run this:', 'Then wait.', 'Ok.'],
    ['npm i runs.', 'It works.'],
    ['Name, Size', 'Notes.', '3', 'Images'],
    ['A quote.', 'Next.', 'Nested'],
  ])
  // A number ends a sentence as well.
  expect(sentencesOf('It was in 2024. Then it stopped.', true)).toEqual(['It was in 2024.', 'Then it stopped.'])
})

it('gives a sentence as soon as it’s over, and never another one for it', () => {
  const long = `${'word '.repeat(100)}end. ${'x'.repeat(900)} Done. ok`
  for (const text of [reply, long, ...markdown]) {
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
