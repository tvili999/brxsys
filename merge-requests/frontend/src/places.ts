import type { ChangedFile } from './contract'
import type { Line } from './diff'
import type { End, Place } from './discussions'

// Between the places of comments and the rows of the changes that are shown.

/** What a place is looked up in. */
export type Rows = { file: ChangedFile; lines: Line[] }

/** The rows from the first to the last one. */
export type Range = { from: number; to: number }

/** How a line is named in a place: by its new number if it has one. Null for what isn't a line. */
export function endOf({ old, new: now }: Line): End | null {
  if (now !== null) return { side: 'new', line: now }
  return old === null ? null : { side: 'old', line: old }
}

const numbered = new WeakMap<Line[], Record<End['side'], Map<number, number>>>()

/** The row of the line, or null when the changes don't show it. */
function rowOf(lines: Line[], { side, line }: End): number | null {
  let rows = numbered.get(lines)
  if (!rows) {
    rows = { old: new Map(), new: new Map() }
    for (const [row, { old, new: now }] of lines.entries()) {
      if (old !== null) rows.old.set(old, row)
      if (now !== null) rows.new.set(now, row)
    }
    numbered.set(lines, rows)
  }
  return rows[side].get(line) ?? null
}

/** The place's rows, or null when its last line isn't shown. It must be in the shown version. */
export function rangeOf(lines: Line[], place: Place): Range | null {
  if (!place.lines) return null
  const to = rowOf(lines, place.lines.end)
  if (to === null) return null
  const from = rowOf(lines, place.lines.start) ?? to
  return { from: Math.min(from, to), to: Math.max(from, to) }
}

/** The place of the rows, whose ends must be lines. */
export function placeOf({ file, lines }: Rows, version: string, { from, to }: Range): Place {
  const [start, end] = [endOf(lines[from]), endOf(lines[to])]
  const { old_path, new_path } = file
  return { version, old_path, new_path, lines: start && end && { start, end } }
}

/** The rows between two, whichever is first, but only within the first one's part of the file. */
export function between(lines: Line[], anchor: number, other: number): Range {
  const step = other < anchor ? -1 : 1
  let last = anchor
  for (let row = anchor; row !== other + step && lines[row] && lines[row].kind !== 'hunk'; row += step) {
    if (endOf(lines[row])) last = row
  }
  return { from: Math.min(anchor, last), to: Math.max(anchor, last) }
}

/** The numbers of the lines, e.g. `86–88`. */
export function numbersOf({ start, end }: NonNullable<Place['lines']>): string {
  return start.line === end.line && start.side === end.side ? `${end.line}` : `${start.line}–${end.line}`
}

/** What a person calls the lines. A number from before the change isn't the one people know. */
export function nameOf(place: Place | null): string {
  if (!place) return 'The whole merge request'
  if (!place.lines) return 'The whole file'
  const { start, end } = place.lines
  const numbers = numbersOf(place.lines)
  if (numbers.includes('–')) return `Lines ${numbers}`
  return start.side === 'old' && end.side === 'old' ? `Removed line ${numbers}` : `Line ${numbers}`
}

/** The name after other words. */
export const inSentence = (name: string) => name.charAt(0).toLowerCase() + name.slice(1)

export const samePlace = (a: Place | null, b: Place | null) => JSON.stringify(a) === JSON.stringify(b)

/**
 * Where to show something in the changes: under a row, under its file with why it isn't at its line,
 * or outside of the files, when it's on the whole merge request or its file isn't there.
 */
export type Spot =
  | ({ kind: 'lines'; file: number } & Range)
  | { kind: 'file'; file: number; why: 'whole' | 'unshown' | 'outdated' | 'newer' }
  | { kind: 'apart'; why: 'whole' | 'gone' }

/** `version` is the one that's shown, which can be older or newer than the place's. */
export function spotOf(files: Rows[], version: string, place: Place | null, outdated: boolean): Spot {
  if (!place) return { kind: 'apart', why: 'whole' }
  const { old_path, new_path } = place
  let file = files.findIndex((it) => it.file.new_path === new_path && it.file.old_path === old_path)
  if (file < 0) file = files.findIndex((it) => it.file.new_path === new_path)
  if (file < 0) return { kind: 'apart', why: 'gone' }
  if (!place.lines) return { kind: 'file', file, why: 'whole' }
  if (place.version !== version) return { kind: 'file', file, why: outdated ? 'outdated' : 'newer' }
  const range = rangeOf(files[file].lines, place)
  return range ? { kind: 'lines', file, ...range } : { kind: 'file', file, why: 'unshown' }
}
