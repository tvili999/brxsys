/** What's read aloud of a reply: its sentences, as they come, and the language they're in. */

import type { Language } from './recognition'

export const LANGUAGE_NAMES: Record<Language, string> = { hu: 'Hungarian', en: 'English' }

/** The longest piece, in characters: a longer sentence would take long to be made into sound. (The
 * provider API takes 1000.) */
const MAX_CHARS = 400

/** The end of a sentence, and what's after it: only that tells that it was one. */
const END = /[.!?…]+["'”’»)\]*_`]*\s+(?=(\S))/gu
/** Words with a full stop that doesn't end the sentence, also before a capital or a number. */
const ABBREVIATION = /(?:^|[\s(])(?:e\.g|i\.e|vs|mrs?|dr|prof|pl|kb|ill|ún|ld)\.\s+$/iu
/** The number or letter of a list's item: it's read with the item. */
const ITEM = /^(?:\d+|\p{L})[.)]+$/u
/** What Markdown puts before a line's text: quotes, bullets and headings. */
const MARKERS = /^(?:\s*(?:>|(?:[-*•]|#+)(?=\s)))*\s*/
/** The first or last line of a code block. */
const FENCE = /^(`{3,}|~{3,})([^`]*)$/

/** The reply's sentences, each question of its list too, without Markdown and code blocks. Until
 * it's `done`, only those that are certainly over: more text never changes the ones it gave before. */
export function sentencesOf(reply: string, done: boolean): string[] {
  const lines = reply.split('\n')
  /** What the code block that a line is in began with. */
  let block: string | null = null
  return lines.flatMap((line, index) => {
    const whole = done || index < lines.length - 1
    const found: string[] = []
    let rest = line.replace(MARKERS, '')
    const fence = FENCE.exec(rest)
    if (block !== null) {
      if (fence?.[1].startsWith(block) && !fence[2].trim()) block = null
      return found
    }
    if (fence) {
      block = fence[1]
      return found
    }
    for (let end = firstEnd(rest, whole); end > 0; end = firstEnd(rest, whole)) {
      const sentence = plain(rest.slice(0, end))
      if (/[\p{L}\p{N}]/u.test(sentence)) found.push(sentence)
      rest = rest.slice(end)
    }
    return found
  })
}

/** Where the first sentence of a line ends; 0 while that isn't known. */
function firstEnd(line: string, whole: boolean): number {
  for (const match of line.matchAll(END)) {
    const end = match.index + match[0].length
    if (end > MAX_CHARS) break
    const sentence = line.slice(0, end)
    if (!/\p{Ll}/u.test(match[1]) && !ABBREVIATION.test(sentence) && !ITEM.test(plain(sentence))) return end
  }
  if (line.length > MAX_CHARS) {
    const start = line.slice(0, MAX_CHARS)
    const pause = Math.max(...[', ', '; ', ': ', ' – '].map((mark) => start.lastIndexOf(mark) + mark.length))
    if (pause > MAX_CHARS / 2) return pause
    return start.lastIndexOf(' ') + 1 || MAX_CHARS
  }
  return whole ? line.length : 0
}

function plain(text: string): string {
  return text
    .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/[`*]+|(?<![\p{L}\p{N}])_+|_+(?![\p{L}\p{N}])/gu, '')
    // The cells of a table's row.
    .replace(/^[\s|]+|[\s|]+$/g, '')
    .replace(/\s*\|[\s|]*/g, ', ')
}

/** Common words of one language that aren't words of the other. */
const WORDS: Record<Language, ReadonlySet<string>> = {
  hu: new Set(
    'az és hogy nem egy ez ezt azt meg de ha van vagy csak kell mit mi milyen melyik legyen minden itt ott akkor még már rendben kész igen ki hol mikor hány lesz volt vannak el fel le be sem mint után majd most küldhető'.split(' '),
  ),
  en: new Set(
    'the and of to it in you that for should what which with are this do does or not on as i your ready send only if when how will would can could from there they we by an at was have has'.split(' '),
  ),
}

/** The language a text is in, or `otherwise` when it doesn't tell. */
export function languageOf(text: string, otherwise: Language): Language {
  let hungarian = 0
  for (const word of text.toLowerCase().match(/\p{L}+/gu) ?? []) {
    if (WORDS.en.has(word)) hungarian -= 1
    else if (/[őű]/.test(word)) hungarian += 2
    else if (WORDS.hu.has(word) || /[áéíóöúü]/.test(word)) hungarian += 1
  }
  return hungarian === 0 ? otherwise : hungarian > 0 ? 'hu' : 'en'
}
