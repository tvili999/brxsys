import { expect, it } from 'vitest'
import type { BoardEvent, Comment } from '../api'
import { timeline } from './timeline'

const at = (minute: number) => `2026-01-01T10:0${minute}:00.000Z`
const comment = (id: number, minute: number): Comment => ({
  id,
  task_id: 1,
  author: 'ann',
  body: 'Hello',
  created_at: at(minute),
  updated_at: at(minute),
})
const event = (id: number, minute: number, kind = 'task.updated'): BoardEvent => ({
  id,
  board_id: 1,
  task_id: 1,
  kind,
  summary: 'changed the title',
  data: {},
  actor: 'ann',
  at: at(minute),
})

const comments = [comment(1, 2), comment(2, 4)]
// Newest first, as the backend lists them.
const events = [event(9, 5), event(8, 4, 'comment.created'), event(7, 3), event(1, 1, 'task.created')]
const keys = (...args: Parameters<typeof timeline>) => timeline(...args).map((item) => item.key)

it('merges comments and events, oldest first', () => {
  expect(keys(comments, events, 'All')).toEqual(['e1', 'c1', 'e7', 'c2', 'e9'])
})

it('leaves out the events of comments, which are shown themselves', () => {
  expect(keys([], [event(8, 4, 'comment.created'), event(9, 5, 'comment.deleted')], 'All')).toEqual([])
})

it('shows only what the filter says', () => {
  expect(keys(comments, events, 'Comments')).toEqual(['c1', 'c2'])
  expect(keys(comments, events, 'History')).toEqual(['e1', 'e7', 'e9'])
})

it('puts a comment before an event of the same time', () => {
  expect(keys([comment(1, 1)], [event(1, 1)], 'All')).toEqual(['c1', 'e1'])
})

it('keeps the lists it was given as they are', () => {
  const given = [...events]
  timeline(comments, given, 'All')
  expect(given).toEqual(events)
})
