/** A row of a file's changes. `hunk` starts a part of the file, and `note` is about the line above. */
export type Line = {
  kind: 'context' | 'added' | 'removed' | 'hunk' | 'note'
  /** Its number before and after the change, where it was there. */
  old: number | null
  new: number | null
  text: string
}

/** A row of the side-by-side view. */
export type Pair = { left: Line | null; right: Line | null }

const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/

/**
 * The lines of one file's diff in unified format. What's before the first `@@` is skipped. After it,
 * every line of the file has a sign in front, so one that starts with `@@` is always a new part.
 */
export function parseDiff(diff: string): Line[] {
  const lines: Line[] = []
  let old = 0
  let now = 0
  const texts = diff.split('\n')
  // What's after the last line break isn't a line.
  if (texts.at(-1) === '') texts.pop()
  for (const text of texts) {
    const hunk = HUNK.exec(text)
    if (hunk) {
      old = Number(hunk[1])
      now = Number(hunk[2])
      lines.push({ kind: 'hunk', old: null, new: null, text })
      continue
    }
    if (lines.length === 0) continue
    // Windows' line ends aren't part of the text.
    const rest = text.slice(1).replace(/\r$/, '')
    if (text[0] === '+') lines.push({ kind: 'added', old: null, new: now++, text: rest })
    else if (text[0] === '-') lines.push({ kind: 'removed', old: old++, new: null, text: rest })
    else if (text[0] === '\\') lines.push({ kind: 'note', old: null, new: null, text: rest.trim() })
    // Some tools drop the space of an empty line.
    else lines.push({ kind: 'context', old: old++, new: now++, text: rest })
  }
  return lines
}

/** The rows side by side: removed lines on the left of the added ones that replace them. */
export function pairLines(lines: Line[]): Pair[] {
  const pairs: Pair[] = []
  let left: Line[] = []
  let right: Line[] = []
  const flush = () => {
    for (let at = 0; at < Math.max(left.length, right.length); at++) {
      pairs.push({ left: left[at] ?? null, right: right[at] ?? null })
    }
    left = []
    right = []
  }
  let above: Line | null = null
  for (const line of lines) {
    // A note belongs to the side of the line it's about.
    const kind = line.kind === 'note' ? above?.kind : line.kind
    if (kind === 'removed') left.push(line)
    else if (kind === 'added') right.push(line)
    else {
      flush()
      pairs.push({ left: line, right: line })
    }
    if (line.kind !== 'note') above = line
  }
  flush()
  return pairs
}

export const TAB_SIZE = 4

/** Letters twice as wide as the others in a monospace font, such as Chinese ones and emoji. */
const WIDE = /[\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff00-\uff60\uffe0-\uffe6]|\p{Extended_Pictographic}/u
// eslint-disable-next-line no-control-regex
const PLAIN = /^[\x20-\x7e]*$/

/** About how many columns wide the text is. */
export function columns(text: string): number {
  if (PLAIN.test(text)) return text.length
  let width = 0
  for (const letter of text) {
    if (letter === '\t') width += TAB_SIZE - (width % TAB_SIZE)
    else width += WIDE.test(letter) ? 2 : 1
  }
  return width
}
