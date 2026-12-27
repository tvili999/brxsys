/** Telling the user's words from the panel's own: while it speaks, on loudspeakers, the microphone may
 * hear both. What was heard is compared with what it was saying at that time. */

/** When a sentence of its own was heard, until null while it still is. One that was paused has several. */
export type Sound = { text: string; from: number; to: number | null }

/** How long after the last sound it may still be heard, from the loudspeakers and the room, in ms. */
export const ECHO_MS = 400

/** A text that was heard, and from when to when. Without `exact`, that's about when its text came. */
export type Heard = { text: string; start: number; end: number; exact: boolean }

export type Compared = {
  /** The text without its own words. */
  text: string
  /** The most words in a row that aren't its own, and how many of those are at the start and the end. */
  run: number
  lead: number
  tail: number
  /** The user said to stop. */
  stop: boolean
  /** It was silent all the time: it's none of its own. */
  alone: boolean
}

/** How long a word takes at least, about, in ms. */
const WORD_MS = 250
/** How far off the times may be, in ms: recognizers without exact ones give their texts late. */
const SLACK_MS = 300
const LATE_MS = 1_500

/** The recognizer's start of a sound may be that much too early, in ms. */
const EARLY_MS = 300
/** So many own words in a row aren't the user's by chance. */
const OWN_RUN = 3
/** How alike an own word and what it was misheard as are at least. */
const ALIKE = 0.6
/** And how alike where a single word decides. */
const SAME = 0.8
const STOPS = new Set(['stop', 'wait', 'várj', 'állj'])

const WORD = /[\p{L}\p{M}\p{N}]+(?:['’][\p{L}\p{M}\p{N}]+)*/gu

/** A number, in digits or words: written one way, it may be heard the other way. */
const NUMBER = new RegExp(
  '^(?:\\d+\\p{L}*' +
    '|zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|(?:thir|four|fif|six|seven|eigh|nine)teen' +
    '|(?:twen|thir|for|fif|six|seven|eigh|nine)ty|hundred|thousand|million|point|percent' +
    '|first|second|third|(?:four|fif|six|seven|eigh|nin|ten|\\p{L}+teen|\\p{L}+tie)th' +
    '|(?:nulla|egy|kettő|két|három|harminc|négy|negyven|ötven|öt|hatvan|hat|hetven|hét|nyolcvan|nyolc|kilencven|kilenc' +
    '|tíz|tizen|húsz|huszon|száz|ezer|millió|egész|tized|század|százalék)+\\p{L}{0,4})$',
  'u',
)

type Word = { text: string; from: number }

const wordsOf = (text: string): Word[] =>
  [...text.matchAll(WORD)].map((match) => ({
    text: match[0].normalize('NFC').toLowerCase().replace(/['’]/g, ''),
    from: match.index,
  }))

/** How alike two words are, from 0 to 1: the share of their letters in the longest parts they have in
 * common, in the same order (as Python's `difflib` has it). */
function likeness(a: string, b: string): number {
  return a.length + b.length === 0 ? 1 : (2 * common(a, b)) / (a.length + b.length)
}

function common(a: string, b: string): number {
  let [best, atA, atB] = [0, 0, 0]
  for (let i = 0; i < a.length; i++) {
    for (let j = 0; j < b.length; j++) {
      let length = 0
      while (i + length < a.length && a[i + length] === b[j + length]) length++
      if (length > best) [best, atA, atB] = [length, i, j]
    }
  }
  if (best === 0) return 0
  return best + common(a.slice(0, atA), b.slice(0, atB)) + common(a.slice(atA + best), b.slice(atB + best))
}

/** A sound that starts later than this after it fell silent isn't its voice, in ms. */
const LATEST_MS = 150

/** Whether a sound that started then may be its own voice. */
export const mayBeOwn = (sounds: readonly Sound[], at: number) =>
  sounds.some(({ from, to }) => at >= from - EARLY_MS && (to === null || at <= to + LATEST_MS))

/** Compares what was heard with what it said then. */
export function compare({ text, start, end, exact }: Heard, sounds: readonly Sound[]): Compared {
  const latest = exact ? LATEST_MS : ECHO_MS
  const alone = !sounds.some(({ from, to }) => from <= end && (to === null || to + latest >= start))
  const slack = exact ? SLACK_MS : LATE_MS
  const near = sounds.filter(({ from, to }) => from <= end + slack && (to === null || to + ECHO_MS + slack >= start))
  const said = near.flatMap((sound) => wordsOf(sound.text)).map((word) => word.text)
  const joined = said.join('')
  const digits = said.some((word) => /\d/.test(word))
  const numbers = said.some((word) => NUMBER.test(word))
  /** Whether words were said one after the other, or most of them, as they're misheard at times. */
  const inOrder = (run: readonly Word[]) => {
    if (run.length === 1) return said.some((known) => likeness(run[0].text, known) >= SAME)
    let pairs = 0
    for (let at = 1; at < run.length; at++) {
      const [one, next] = [run[at - 1].text, run[at].text]
      const follows = (word: string | undefined) => word !== undefined && likeness(next, word) >= ALIKE
      if (said.some((word, index) => likeness(one, word) >= ALIKE && (follows(said[index + 1]) || follows(said[index + 2])))) pairs++
    }
    return pairs > (run.length - 1) / 2
  }
  const isIn = (word: string) =>
    said.includes(word) ||
    // Compounds may be cut into words, and names spelled.
    ((word.length > 3 || word.length === 1) && joined.includes(word)) ||
    (NUMBER.test(word) && (digits || (numbers && /\d/.test(word)))) ||
    said.some((known) => likeness(word, known) >= ALIKE)

  const words = wordsOf(text)
  const everSaid = sounds.flatMap((sound) => wordsOf(sound.text))
  const saysStop = ({ text }: Word) =>
    STOPS.has(text) && !everSaid.some((known) => likeness(text, known.text) >= SAME)
  const own = words.map((word, index) => {
    // Where in the phrase it was isn't told. There may be more in it than the words understood, so it's
    // only sure how many came before and after it.
    const earliest = start + index * WORD_MS - slack
    const latest = end - (words.length - 1 - index) * WORD_MS + slack
    const sounded = near.some(({ from, to }) => from <= latest && (to === null || to + ECHO_MS >= earliest))
    return !alone && sounded && !saysStop(word) && isIn(word.text)
  })

  let run = 0
  let kept = ''
  const runs = runsOf(own)
  for (const [index, { isOwn, from, to }] of runs.entries()) {
    if (!isOwn) run = Math.max(run, to - from)
    // A few in the middle of what the user says are theirs, such as "the", and so are those that it
    // didn't say in this order.
    const inside = index > 0 && index < runs.length - 1
    const all = runs.length === 1
    if (isOwn && (all || (!(inside && to - from < OWN_RUN) && inOrder(words.slice(from, to))))) continue
    kept += text.slice(from === 0 ? 0 : words[from].from, to === words.length ? undefined : words[to].from)
  }
  const [first, last] = [runs.at(0), runs.at(-1)]
  return {
    text: kept.trim(),
    run,
    lead: first && !first.isOwn ? first.to : 0,
    tail: last && !last.isOwn ? last.to - last.from : 0,
    stop: words.some(saysStop),
    alone,
  }
}

/** The runs of own words and of others, each from an index to the one after its last. */
function runsOf(own: readonly boolean[]) {
  const runs: { isOwn: boolean; from: number; to: number }[] = []
  for (const [index, isOwn] of own.entries()) {
    const last = runs.at(-1)
    if (last?.isOwn === isOwn) last.to = index + 1
    else runs.push({ isOwn, from: index, to: index + 1 })
  }
  return runs
}
