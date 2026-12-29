import { expect, it } from 'vitest'
import type { EventPage } from '../api'
import { NO_EVENTS, withLatest, withOlder } from './eventPages'

/** Events `from` down to `to`. */
const page = (from: number, to: number, more: boolean): EventPage => ({
  events: Array.from({ length: from - to + 1 }, (_, i) => ({
    id: from - i,
    board_id: 1,
    task_id: 1,
    kind: 'task.updated',
    summary: '',
    data: {},
    actor: 'ann',
    at: '2026-01-01T10:00:00.000Z',
  })),
  more,
})

it('keeps the older events when the latest are loaded again', () => {
  const held = withOlder(withLatest(NO_EVENTS, page(20, 11, true)), page(10, 1, false), 11)
  expect(held).toEqual(page(20, 1, false))
  expect(withLatest(held, page(22, 13, true))).toEqual(page(22, 1, false))
  expect(withLatest(page(20, 11, true), page(22, 13, true))).toEqual(page(22, 11, true))
  // The same ones again, with nothing older held.
  expect(withLatest(page(20, 11, true), page(20, 11, true))).toEqual(page(20, 11, true))
})

it('starts over when events in between are missing', () => {
  expect(withLatest(page(20, 1, false), page(40, 31, true))).toEqual(page(40, 31, true))
})

it('takes a page that has everything', () => {
  expect(withLatest(page(5, 1, false), page(6, 1, false))).toEqual(page(6, 1, false))
})

it('leaves out an older page that doesn’t follow what’s held', () => {
  const held = page(40, 31, true)
  expect(withOlder(held, page(10, 1, false), 11)).toBe(held)
  expect(withOlder(held, { events: [], more: false }, 31)).toEqual(page(40, 31, false))
})
