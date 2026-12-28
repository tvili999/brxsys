import { expect, it } from 'vitest'
import type { BoardEvent } from '../api'
import { daysOf, entriesOf, filterEntries, SHOWN, shownEntries } from './activity'
import { at, event, known, run, skipIds, step } from './entryFixtures'

/** The entries as they're read. */
const read = (events: BoardEvent[]) => entriesOf(events, known()).map(({ who, text }) => who + text)

it('makes one entry of a step’s start and end, at its end', () => {
  const of = (id: number, what: string, minute: number) => event('run.step', { run_id: 7, step_id: id, step: 'Check', what }, { at: at(minute) })
  const runs = [run({ steps: [step(70, { status: 'failed' }), step(71, { round: 2 })] })]
  const entries = entriesOf([of(71, 'succeeded', 35), of(71, 'started', 23), of(70, 'failed', 22), of(70, 'waiting', 20), of(70, 'started', 10)], known({ runs }))
  expect(entries.map(({ who, text }) => who + text)).toEqual([
    'Check (attempt 2) finished after 12 min',
    'Check failed after 12 min',
    'Check stopped without reporting; it may wait for an answer',
  ])
  expect(entries[0].at).toBe(at(35))
  expect(entries.map(({ pick }) => pick)).toEqual([
    { run: 7, step: 71 },
    { run: 7, step: 70 },
    { run: 7, step: 70 },
  ])
})

it('makes one entry of a step from before its events had the data', () => {
  const old = (summary: string) => event('run.step', { run_id: 7, step_id: 70 }, { summary: `#1: ${summary}` })
  expect(read([old('“Check” succeeded'), old('started “Check” (session 3)')])).toEqual(['Check finished after 12 min'])
})

it('makes one entry of files attached in a row by the same user', () => {
  const file = (more: Partial<BoardEvent> = {}, data = {}) => event('attachment.created', { filename: 'a.png', ...data }, more)
  expect(read([file(), event('comment.created'), file(), file()])).toEqual(['ann attached 3 files'])
  // Also when the first one's name isn't known.
  const [old] = entriesOf([file({}, { filename: undefined }), file()], known())
  expect([old.look, old.text]).toEqual(['attached', ' attached 2 files'])
  expect(read([file(), file({ actor: 'bob' }), file({ actor: 'bob' })])).toEqual(['ann attached “a.png”', 'bob attached 2 files'])
  expect(read([file(), event('task.unflagged'), file()])).toHaveLength(3)
  expect(read([file(), file({}, { via: 'agent', session: 3 })])).toHaveLength(2)
  // Not across midnight.
  const [late, early] = [new Date(2026, 0, 4, 23, 59).toISOString(), new Date(2026, 0, 5, 0, 1).toISOString()]
  expect(read([file({ at: early }), file({ at: late })])).toHaveLength(2)
})

it('shows a move between boards once', () => {
  const data = { from_board: 1, to_board: 2, from_column: 1, to_column: 9, index: 0, column: 'Ideas', board: 'Ops' }
  const [left, entered] = [event('task.moved', data, { board_id: 1 }), event('task.moved', data, { board_id: 2 })]
  expect(read([left, entered])).toEqual(['ann moved it to Ideas on “Ops”'])
  // The same move made again later is another one.
  skipIds(5)
  const [again, there] = [event('task.moved', data, { board_id: 1 }), event('task.moved', data, { board_id: 2 })]
  expect(read([left, entered, again, there])).toHaveLength(2)
})

it('leaves comments out, and filters the rest', () => {
  const kinds = ['comment.created', 'task.created', 'task.moved', 'task.flagged', 'task.unflagged', 'run.started', 'run.step', 'run.ended', 'task.updated', 'attachment.created', 'task.sang']
  const entries = entriesOf(kinds.map((kind) => event(kind)), known())
  const count = (filter: Parameters<typeof filterEntries>[1]) => filterEntries(entries, filter).length
  expect([count('all'), count('moves'), count('runs'), count('edits')]).toEqual([10, 2, 5, 3])
})

it('puts the entries under their days', () => {
  const on = (day: number, hour: number, minute: number) => event('task.unflagged', {}, { at: new Date(2026, 0, day, hour, minute).toISOString() })
  const days = (...events: BoardEvent[]) => daysOf(entriesOf(events, known()), new Date(2026, 0, 5, 9)).map(({ day, entries }) => [day, entries.length])
  const friday = new Date(2026, 0, 2).toLocaleDateString(undefined, { weekday: 'long' })
  expect(days(on(5, 0, 0), on(4, 23, 59), on(4, 0, 0), on(2, 12, 0))).toEqual([['Today', 1], ['Yesterday', 2], [friday, 1]])
  // Each day once, also when the server's clock is ahead or was set back.
  expect(days(on(7, 0, 1), on(6, 0, 1), on(5, 8, 0))).toEqual([['Today', 3]])
  expect(days(on(5, 0, 1), on(4, 23, 59), on(5, 0, 0))).toEqual([['Today', 2], ['Yesterday', 1]])
})

it('shows the latest entries, or everything since the oldest one opened', () => {
  const entries = entriesOf(Array.from({ length: 80 }, () => event('task.unflagged')), known())
  expect(shownEntries(entries, null)).toEqual(entries.slice(0, SHOWN))
  const since = entries[59].id
  expect(shownEntries(entries, since)).toHaveLength(60)
  // A new one doesn't push the oldest one out.
  const newer = { ...entries[0], id: entries[0].id + 1 }
  expect(shownEntries([newer, ...entries], since)).toHaveLength(61)
})
