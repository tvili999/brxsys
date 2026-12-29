import { expect, it } from 'vitest'
import type { Comment } from '../api'
import { orderComments } from './timeline'

const at = (minute: number) => `2026-01-01T10:0${minute}:00.000Z`
const comment = (id: number, minute: number): Comment => ({
  id,
  task_id: 1,
  author: 'ann',
  body: 'Hello',
  created_at: at(minute),
  updated_at: at(minute),
})

const comments = [comment(1, 2), comment(2, 4), comment(3, 4)]
const ids = (items: { id: number }[]) => items.map((item) => item.id)

it('orders comments from the oldest or the newest', () => {
  expect(ids(orderComments(comments, 'oldest'))).toEqual([1, 2, 3])
  expect(ids(orderComments(comments, 'newest'))).toEqual([3, 2, 1])
})

it('keeps the list it was given as it is', () => {
  const given = [...comments]
  orderComments(given, 'newest')
  expect(given).toEqual(comments)
})
