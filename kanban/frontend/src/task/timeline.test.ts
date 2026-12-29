import { expect, it } from 'vitest'
import type { BoardEvent, Comment } from '../api'
import { historyOf, orderComments } from './timeline'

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

const comments = [comment(1, 2), comment(2, 4), comment(3, 4)]
// Newest first, as the backend lists them.
const events = [event(9, 5), event(8, 4, 'comment.created'), event(7, 3), event(1, 1, 'task.created')]
const ids = (items: { id: number }[]) => items.map((item) => item.id)

it('orders comments from the oldest or the newest', () => {
  expect(ids(orderComments(comments, 'oldest'))).toEqual([1, 2, 3])
  expect(ids(orderComments(comments, 'newest'))).toEqual([3, 2, 1])
})

it('lists the history oldest first, without the events of comments', () => {
  expect(ids(historyOf(events))).toEqual([1, 7, 9])
})

it('keeps the lists it was given as they are', () => {
  const [givenComments, givenEvents] = [[...comments], [...events]]
  orderComments(givenComments, 'newest')
  historyOf(givenEvents)
  expect(givenComments).toEqual(comments)
  expect(givenEvents).toEqual(events)
})
