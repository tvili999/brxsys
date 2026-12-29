import { expect, it } from 'vitest'
import { subtaskProgress } from './progress'

it('counts each subtask once', () => {
  const subtasks = [
    { done: true, waiting_on: 0 },
    { done: false, waiting_on: 2 },
    { done: false, waiting_on: 0 },
    { done: false, waiting_on: 0 },
  ]
  expect(subtaskProgress(subtasks)).toEqual({ total: 4, done: 1, waiting: 1, open: 2 })
})

it('counts a done subtask as done, also when it still waits on something', () => {
  expect(subtaskProgress([{ done: true, waiting_on: 1 }])).toEqual({ total: 1, done: 1, waiting: 0, open: 0 })
})

it('is all zero without subtasks', () => {
  expect(subtaskProgress([])).toEqual({ total: 0, done: 0, waiting: 0, open: 0 })
})
