import { expect, it } from 'vitest'
import { reloadsTask } from './reloads'

it('reloads for the runs of the open task only', () => {
  for (const kind of ['run.started', 'run.step', 'run.ended', 'run.sessions_removed']) {
    expect(reloadsTask({ kind, task_id: 7 }, 7)).toBe(true)
    expect(reloadsTask({ kind, task_id: 8 }, 7)).toBe(false)
    expect(reloadsTask({ kind, task_id: 7 }, null)).toBe(false)
    expect(reloadsTask({ kind, task_id: null }, null)).toBe(false)
  }
})

it('reloads for the changes of any task, which may be linked to it', () => {
  expect(reloadsTask({ kind: 'task.moved', task_id: 8 }, 7)).toBe(true)
  expect(reloadsTask({ kind: 'comment.created', task_id: 7 }, 7)).toBe(true)
  expect(reloadsTask({ kind: 'column.renamed', task_id: null }, 7)).toBe(true)
})

it('does not reload for what the page does not show', () => {
  expect(reloadsTask({ kind: 'settings.updated', task_id: null }, 7)).toBe(false)
  expect(reloadsTask({ kind: 'pipeline.updated', task_id: null }, 7)).toBe(false)
})
