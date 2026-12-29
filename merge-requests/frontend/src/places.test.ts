import { describe, expect, it } from 'vitest'
import type { ChangedFile } from './contract'
import { parseDiff } from './diff'
import type { End, Place } from './discussions'
import { between, nameOf, placeOf, rangeOf, spotOf } from './places'

const rows = (path: string, diff: string) => {
  const file: ChangedFile = { old_path: path, new_path: path, change: 'changed', added: 0, removed: 0, diff, no_diff: null, generated: false }
  return { file, lines: parseDiff(diff) }
}
// Rows: 0 hunk, 1 context 10/10, 2-3 removed 11-12, 4 added 11, 5 context 13/12, 6 hunk, 7 added 30, 8 note
const a = rows('a', '@@ -10,4 +10,3 @@\n x\n-b\n-c\n+d\n y\n@@ -30,0 +30 @@\n+z\n\\ No newline\n')
const files = [rows('b', ''), a]
const on = (side: End['side'], line: number): End => ({ side, line })
const place = (start: End, end = start, version = '2'): Place => ({ version, old_path: 'a', new_path: 'a', lines: { start, end } })

describe('places', () => {
  it('are the same after going to rows and back', () => {
    for (const [from, to, start, end] of [
      [1, 1, on('new', 10), on('new', 10)],
      [2, 2, on('old', 11), on('old', 11)],
      [4, 4, on('new', 11), on('new', 11)],
      [3, 5, on('old', 12), on('new', 12)],
    ] as const) {
      const made = placeOf(a, '2', { from, to })
      expect(made).toEqual(place(start, end))
      expect(rangeOf(a.lines, made)).toEqual({ from, to })
    }
  })

  it('find an unchanged line by either number', () => {
    expect(rangeOf(a.lines, place(on('old', 13)))).toEqual({ from: 5, to: 5 })
  })

  it('go up and down, but stay in their part of the file', () => {
    expect(between(a.lines, 4, 1)).toEqual({ from: 1, to: 4 })
    expect(between(a.lines, 4, 7)).toEqual({ from: 4, to: 5 })
    expect(between(a.lines, 4, 0)).toEqual({ from: 1, to: 4 })
    expect(between(a.lines, 7, 8)).toEqual({ from: 7, to: 7 })
  })

  it('have names', () => {
    expect(nameOf(place(on('new', 85)))).toBe('Line 85')
    expect(nameOf(place(on('old', 82)))).toBe('Removed line 82')
    expect(nameOf(place(on('old', 82), on('new', 85)))).toBe('Lines 82–85')
    expect(nameOf({ ...place(on('new', 1)), lines: null })).toBe('The whole file')
    expect(nameOf(null)).toBe('The whole merge request')
  })
})

describe('spotOf', () => {
  const spot = (where: Place | null, outdated = false) => spotOf(files, '2', where, outdated)

  it('puts a comment under its last line', () => {
    expect(spot(place(on('old', 11), on('new', 11)))).toEqual({ kind: 'lines', file: 1, from: 2, to: 4 })
  })

  it('puts it at its line in an older version that is still shown', () => {
    expect(spot(place(on('new', 10)), true)).toMatchObject({ kind: 'lines' })
  })

  it('says why it isn’t at a line', () => {
    const why = (where: Place | null, outdated?: boolean) => spot(where, outdated)
    expect(why(place(on('new', 20)))).toEqual({ kind: 'file', file: 1, why: 'unshown' })
    expect(why(place(on('new', 10), on('new', 10), '1'), true)).toEqual({ kind: 'file', file: 1, why: 'outdated' })
    expect(why(place(on('new', 10), on('new', 10), '3'))).toEqual({ kind: 'file', file: 1, why: 'newer' })
    expect(why({ ...place(on('new', 10)), lines: null })).toEqual({ kind: 'file', file: 1, why: 'whole' })
    expect(why({ ...place(on('new', 10)), new_path: 'c' }, true)).toEqual({ kind: 'apart', why: 'gone' })
    expect(why(null)).toEqual({ kind: 'apart', why: 'whole' })
  })
})
