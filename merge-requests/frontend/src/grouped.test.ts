import { describe, expect, it } from 'vitest'
import { parseDiff } from './diff'
import type { Discussion, Place } from './discussions'
import type { Draft } from './drafts'
import { groupThings, type Grouped } from './grouped'

const rows = (path: string) => ({
  file: { old_path: path, new_path: path, change: 'changed', added: 1, removed: 0, diff: '', no_diff: null, generated: false } as const,
  lines: parseDiff('@@ -1,2 +1,3 @@\n x\n+y\n z\n'),
})
const files = [rows('a'), rows('b')]
const place = (path: string, line: number, version = '2'): Place => ({
  version,
  old_path: path,
  new_path: path,
  lines: { start: { side: 'new', line }, end: { side: 'new', line } },
})
const discussion = (id: string, where: Place | null, more: Partial<Discussion> = {}): Discussion => ({
  id,
  place: where,
  outdated: false,
  resolvable: true,
  resolved: false,
  comments: [{ id: `c${id}`, author: 'Ben', mine: false, body: 'x', created_at: '' }],
  ...more,
})
const draft = (id: string, more: Partial<Draft>): Draft => ({ id, kind: 'start', place: null, discussion: null, comment: null, body: 'x', sent: null, ...more })

function group(discussions: Discussion[] | null, drafts: Draft[] = [], version = '2', known = new Map<string, Place>(), before: Grouped | null = null) {
  return groupThings({ files, version, discussions, drafts, known }, before)
}
const ids = (grouped: Grouped) => grouped.all.map(({ id }) => id)

describe('groupThings', () => {
  it('orders them as they are on the page, and counts them', () => {
    const grouped = group(
      [
        discussion('gone', place('c', 1), { outdated: true }),
        discussion('old', place('a', 1, '1'), { outdated: true }),
        discussion('third', place('a', 3), { resolved: true }),
        discussion('second', place('a', 2)),
        discussion('whole', null),
        discussion('other', place('b', 1)),
      ],
      [draft('mine', { place: place('a', 2) })],
    )
    expect(ids(grouped)).toEqual(['whole', 'second', 'mine', 'third', 'old', 'other', 'gone'])
    expect(grouped.files[0]).toMatchObject({ open: 2, comments: 3 })
    expect(grouped.apart).toHaveLength(2)
  })

  it('leaves discussions where they are while newer changes aren’t shown', () => {
    const known = new Map<string, Place>()
    group([discussion('1', place('a', 2))], [], '2', known)
    const moved = [discussion('1', place('a', 3, '3')), discussion('2', place('a', 1, '3'))]
    const spots = group(moved, [], '2', known).all.map(({ spot }) => spot)
    expect(spots).toMatchObject([{ kind: 'lines', to: 2 }, { kind: 'file', why: 'newer' }])
  })

  it('keeps what was written for something that’s gone, once that’s known', () => {
    const reply = draft('r', { kind: 'reply', discussion: '1' })
    expect(ids(group(null, [reply]))).toEqual([])
    expect(ids(group([discussion('1', null)], [reply]))).toEqual(['1'])
    expect(ids(group([], [reply]))).toEqual(['r'])
    // A new text for a comment too, when only the comment is gone.
    const edit = (comment: string) => draft('e', { kind: 'edit', discussion: '1', comment })
    expect(ids(group([discussion('1', null)], [edit('c1')]))).toEqual(['1'])
    expect(ids(group([discussion('1', null)], [edit('c2')]))).toEqual(['1', 'e'])
  })

  it('keeps the objects of files where nothing changed', () => {
    const all = [discussion('1', place('a', 1)), discussion('2', place('b', 1))]
    const writing = draft('d', { place: place('b', 2) })
    const before = group(all, [writing])
    const typed = group(all, [{ ...writing, body: 'xy' }], '2', new Map(), before)
    expect(typed.files[1]).toBe(before.files[1])
    const answered = group([all[0], { ...all[1], resolved: true }], [writing], '2', new Map(), before)
    expect(answered.files[0]).toBe(before.files[0])
    expect(answered.files[1]).not.toBe(before.files[1])
  })
})
