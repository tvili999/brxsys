import type { Node } from 'prosemirror-model'

/**
 * The text a thread is about, with some of the text around it: what it's found by after the page
 * changed. All of it is the text as it reads, so how the Markdown is written doesn't matter.
 */
export type Anchor = {
  quote: string
  prefix: string
  suffix: string
  /** How far into the page's text it was. It only tells apart places that are alike. */
  position: number
}

/** A piece of a text or of a document, from its first character to after its last. */
export type Range = { from: number; to: number }

/** How much is kept from each side. */
const AROUND = 64
/** The longest text to comment on, as the backend's `MAX_QUOTE`. */
export const MAX_QUOTE = 20_000

/** What stands for an image and the like in the text. */
const OBJECT = '\uFFFC'

// The text of a document

/**
 * A document's text, with a line for each block of text but the empty ones, which the Markdown doesn't keep, and where each piece of it is in the
 * document. An image or another thing within the text is one character.
 */
export class PageText {
  readonly text: string
  /** Pieces whose characters follow each other in the document too: where they start in each. */
  private readonly pieces: { at: number; pos: number }[] = []

  constructor(doc: Node) {
    const parts: string[] = []
    let length = 0
    const add = (part: string, pos: number) => {
      this.pieces.push({ at: length, pos })
      parts.push(part)
      length += part.length
    }
    doc.descendants((node, pos) => {
      if (node.isTextblock && node.content.size && length) add('\n', pos)
      if (node.isText) add(node.text!, pos)
      else if (node.isInline) add(node.type.name === 'hard_break' ? '\n' : OBJECT, pos)
    })
    this.text = parts.join('')
  }

  private pieceAt(low: number, high: number, before: (piece: { at: number; pos: number }) => boolean) {
    while (low < high) {
      const middle = (low + high + 1) >> 1
      if (before(this.pieces[middle])) low = middle
      else high = middle - 1
    }
    return this.pieces[low]
  }

  /** The place in the document of the character at `at`. */
  private posOf(at: number): number {
    const piece = this.pieceAt(0, this.pieces.length - 1, (one) => one.at <= at)
    return piece.pos + at - piece.at
  }

  /** The first character at or after a place in the document. */
  private atOf(pos: number): number {
    if (!this.pieces.length || pos <= this.pieces[0].pos) return 0
    const piece = this.pieceAt(0, this.pieces.length - 1, (one) => one.pos <= pos)
    const next = this.pieces[this.pieces.indexOf(piece) + 1]?.at ?? this.text.length
    return Math.min(piece.at + pos - piece.pos, next)
  }

  /** A piece of the text in the document. */
  inDocument({ from, to }: Range): Range {
    return { from: this.posOf(from), to: this.posOf(to - 1) + 1 }
  }

  /** The text between two places of the document, without the spaces at its ends; null without any. */
  within({ from, to }: Range): Range | null {
    const [start, end] = [this.atOf(from), this.atOf(to)]
    const text = this.text.slice(start, end)
    // An image alone has no text to find it by.
    if (!text.replaceAll(OBJECT, '').trim()) return null
    return { from: start + text.length - text.trimStart().length, to: end - (text.length - text.trimEnd().length) }
  }

  /** What finds a piece of the text again. */
  anchorOf({ from, to }: Range): Anchor {
    return {
      quote: whole(this.text.slice(from, to)),
      prefix: whole(this.text.slice(Math.max(0, from - AROUND), from)),
      suffix: whole(this.text.slice(to, to + AROUND)),
      position: from,
    }
  }
}

/** Without half of a character (an emoji's, say) at its ends, which can't be sent. */
const whole = (text: string) => text.replace(/^[\uDC00-\uDFFF]|[\uD800-\uDBFF]$/g, '')

/** A text as it's shown to people. */
export const readable = (quote: string) => quote.replaceAll(OBJECT, ' ').replace(/\s+/g, ' ').trim()

export const sameAnchor = (a: Anchor, b: Anchor) =>
  a.quote === b.quote && a.prefix === b.prefix && a.suffix === b.suffix && a.position === b.position

// Finding a text again

/** Texts that are found wherever they are, whatever is around them. */
const TELLING = 20
/** How many places with the same text are looked at. */
const MANY = 2000

type Found = Range & { score: number }

/** How many characters two texts have alike from their start, or up to their end. */
function alike(a: string, b: string, fromEnd: boolean): number {
  const most = Math.min(a.length, b.length)
  let count = 0
  while (count < most && (fromEnd ? a[a.length - 1 - count] === b[b.length - 1 - count] : a[count] === b[count])) count++
  return count
}

/**
 * Whether a place with the same text is one that was beside it all along: its whole line is, word for
 * word, another of the lines around it, and not its own. Lines cut off at the ends don't count.
 */
function isAnother(text: string, { from, to }: Range, { quote, prefix, suffix }: Anchor): boolean {
  if (text.slice(from, to) !== quote || quote.includes('\n')) return false
  const lineOf = (all: string, at: number) => {
    const end = all.indexOf('\n', at)
    return all.slice(all.slice(0, at).lastIndexOf('\n') + 1, end === -1 ? all.length : end)
  }
  const all = prefix + quote + suffix
  // A longer line than all of it can't be one of its lines, so no more of the text is looked at.
  const start = Math.max(0, from - all.length)
  const line = lineOf(text.slice(start, to + all.length), from - start)
  if (lineOf(all, prefix.length) === line) return false
  const lines = all.split('\n')
  // One short of `AROUND` when half of a character was left out.
  if (prefix.length >= AROUND - 1) lines.shift()
  if (suffix.length >= AROUND - 1) lines.pop()
  return lines.includes(line)
}

/**
 * The place with exactly this text whose surroundings are the most alike, and `share`, how much of
 * them is. Among places that are alike it's the one closest to where it was.
 */
function findExact(text: string, anchor: Anchor): (Found & { share: number }) | null {
  const { quote, prefix, suffix, position } = anchor
  if (!quote) return null
  let best: (Found & { share: number }) | null = null
  let at = text.indexOf(quote)
  for (let count = 0; at !== -1 && count < MANY; count++) {
    const to = at + quote.length
    if (isAnother(text, { from: at, to }, anchor)) {
      at = text.indexOf(quote, at + 1)
      continue
    }
    const around =
      alike(text.slice(Math.max(0, at - prefix.length), at), prefix, true) + alike(text.slice(to, to + suffix.length), suffix, false)
    const score = quote.length + around
    if (!best || score > best.score || (score === best.score && Math.abs(at - position) < Math.abs(best.from - position))) {
      const length = prefix.length + suffix.length
      best = { from: at, to, score, share: length ? around / length : 1 }
    }
    at = text.indexOf(quote, at + 1)
  }
  return best
}

type Word = Range & { word: string }

/** Words, and each other character that isn't a space. Scripts without spaces go by character. */
const WORD = /[\p{sc=Han}\p{sc=Hiragana}\p{sc=Katakana}\p{sc=Thai}]|(?:(?![\p{sc=Han}\p{sc=Hiragana}\p{sc=Katakana}\p{sc=Thai}])[\p{L}\p{M}\p{N}_])+|[^\s]/gu

const wordsOf = (text: string): Word[] =>
  Array.from(text.matchAll(WORD), (match) => ({ word: match[0].toLowerCase(), from: match.index, to: match.index + match[0].length }))

/** The most words of a text that are looked for at once. A longer one is found by its two ends. */
const LONG = 200

/** What an edit costs. Of ways with as many edits, the one that keeps more of the text costs less. */
const EDIT = 1e6
/** Words that were added cost less than those that are gone: several are often added at once. */
const ADDED = 0.4 * EDIT

/** How alike two short texts are, by their pairs of characters: from 0 to 1. */
function likeness(a: string, b: string): number {
  const pairs = (text: string) => Array.from({ length: Math.max(text.length - 1, 0) }, (_, index) => text.slice(index, index + 2).toLowerCase())
  const [left, right] = [pairs(a), pairs(b)]
  const total = left.length + right.length
  if (!total) return a === b ? 1 : 0
  let both = 0
  for (const pair of left) {
    const at = right.indexOf(pair)
    if (at === -1) continue
    right.splice(at, 1)
    both++
  }
  return (2 * both) / total
}

/**
 * The place that takes the fewest words added, removed or replaced to become the text with its
 * surroundings; null when what's there isn't that text any more.
 */
function findEdited(text: string, words: Word[], anchor: Anchor): Range | null {
  const quote = wordsOf(anchor.quote)
  if (!quote.length || !words.length) return null
  if (quote.length > LONG) {
    const half = LONG / 2
    const head = anchor.quote.slice(0, quote[half - 1].to)
    const tail = anchor.quote.slice(quote.at(-half)!.from)
    const start = findEdited(text, words, { ...anchor, quote: head, suffix: '' })
    const end = findEdited(text, words, { ...anchor, quote: tail, prefix: '' })
    return start && end ? (start.from < end.to ? { from: start.from, to: end.to } : null) : (start ?? end)
  }
  const before = wordsOf(anchor.prefix)
  const after = wordsOf(anchor.suffix)
  // The outermost word on each side can be cut in half.
  if (before.length > 3) before.shift()
  if (after.length > 3) after.pop()
  const wanted = [...before, ...quote, ...after]
  const first = before.length
  const last = first + quote.length
  const size = wanted.length + 1

  // One column of the edit distance's table for each word of the text. The way to each cell also
  // tells where the quote starts and ends on it, and how much of the quote and of the rest it has.
  let cost = Float64Array.from({ length: size }, (_, index) => index * EDIT)
  let [start, end, inQuote, around] = [new Int32Array(size), new Int32Array(size), new Int32Array(size), new Int32Array(size)]
  let cost2 = new Float64Array(size)
  let [start2, end2, inQuote2, around2] = [new Int32Array(size), new Int32Array(size), new Int32Array(size), new Int32Array(size)]
  let best = { cost: Infinity, start: 0, end: 0, inQuote: 0, around: 0 }
  for (let at = 1; at <= words.length; at++) {
    const { word } = words[at - 1]
    cost2[0] = start2[0] = end2[0] = inQuote2[0] = around2[0] = 0
    for (let index = 1; index < size; index++) {
      const same = wanted[index - 1].word === word
      const replaced = cost[index - 1] + (same ? -word.length : EDIT)
      const added = cost[index] + ADDED
      const removed = cost2[index - 1] + EDIT
      const isQuote = index > first && index <= last
      if (added < replaced && added < removed) {
        cost2[index] = added
        start2[index] = start[index]
        end2[index] = end[index]
        inQuote2[index] = inQuote[index]
        around2[index] = around[index]
        continue
      }
      const across = replaced <= removed
      const from = index - 1
      cost2[index] = across ? replaced : removed
      start2[index] = index === first + 1 ? (across ? at - 1 : at) : across ? start[from] : start2[from]
      end2[index] = index === last ? at : across ? end[from] : end2[from]
      const matched = across && same ? word.length : 0
      inQuote2[index] = (across ? inQuote[from] : inQuote2[from]) + (isQuote ? matched : 0)
      around2[index] = (across ? around[from] : around2[from]) + (isQuote ? 0 : matched)
    }
    ;[cost, cost2] = [cost2, cost]
    ;[start, start2] = [start2, start]
    ;[end, end2] = [end2, end]
    ;[inQuote, inQuote2] = [inQuote2, inQuote]
    ;[around, around2] = [around2, around]
    const m = size - 1
    const placeOf = (index: number) => words[Math.min(index, words.length - 1)].from
    // Of those that are alike, the one nearest to where it was.
    const better =
      cost[m] - best.cost ||
      Math.abs(placeOf(start[m]) - anchor.position) - Math.abs(placeOf(best.start) - anchor.position)
    if (better < 0) best = { cost: cost[m], start: start[m], end: end[m], inQuote: inQuote[m], around: around[m] }
  }
  if (best.start >= best.end) return null

  const found = { from: words[best.start].from, to: words[best.end - 1].to }
  const length = (list: Word[]) => list.reduce((sum, { word }) => sum + word.length, 0)
  const outside = length(before) + length(after)
  const share = best.inQuote / length(quote)
  const shareAround = outside ? best.around / outside : 1
  const here =
    (share >= 0.5 && (shareAround >= 0.4 || best.inQuote >= TELLING)) ||
    (shareAround >= 0.6 && (share >= 0.3 || likeness(anchor.quote.slice(0, 400), text.slice(found.from, Math.min(found.to, found.from + 400))) >= 0.5))
  return here ? found : null
}

/** Whether a text is found in the page as it is, with all that was around it. */
export function isExact(text: string, anchor: Anchor): boolean {
  return findExact(text, anchor)?.share === 1
}

/**
 * Finds a thread's text in the page's, wherever it is now and also when it was edited; null when it's gone.
 * `anchors` are the texts it's known by, the latest first.
 */
export function locate(text: string, anchors: Anchor[]): Range | null {
  const range = ({ from, to }: Range): Range => ({ from, to })
  const exact = anchors.flatMap((anchor) => findExact(text, anchor) ?? [])
  // The same text with other surroundings: where it was last tells more than where it was at first.
  const same = anchors.every(({ quote }) => quote === anchors[0].quote) && exact[0]?.share >= 0.5
  const untouched = exact.find(({ share }) => share === 1)
  if (untouched && (untouched === exact[0] || !same)) return range(untouched)
  // With an edit nearby.
  const near = exact.filter(({ share }) => share >= 0.5).sort((a, b) => b.score - a.score)
  if (near.length) return range(same ? exact[0] : near[0])
  const words = wordsOf(text)
  for (const anchor of anchors) {
    const place = findEdited(text, words, anchor)
    const edited = place && !isAnother(text, place, anchor) ? place : null
    // All of it is there, though not all of what was around it.
    const all = edited && exact.find(({ from, to }) => from <= edited.from && edited.to <= to)
    if (edited) return all ? range(all) : edited
  }
  // Moved somewhere else.
  const moved = exact.find(({ from, to }) => to - from >= TELLING)
  return moved ? range(moved) : null
}
