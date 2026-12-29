import type { TaskRef } from '../api'

/** How many subtasks are done, wait on another task, or can be worked on. */
export function subtaskProgress(subtasks: Pick<TaskRef, 'done' | 'waiting_on'>[]) {
  const done = subtasks.filter((s) => s.done).length
  const waiting = subtasks.filter((s) => !s.done && s.waiting_on > 0).length
  return { total: subtasks.length, done, waiting, open: subtasks.length - done - waiting }
}
