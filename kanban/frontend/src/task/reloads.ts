import type { BoardEvent } from '../api'

/**
 * Whether an event may have changed what the page of task `open` shows. Any task's own changes may,
 * as the page also shows the tasks it's linked to; runs only when they're its own.
 */
export const reloadsTask = ({ kind, task_id }: Pick<BoardEvent, 'kind' | 'task_id'>, open: number | null) =>
  /^(task|comment|attachment|column|type)\./.test(kind) || (kind.startsWith('run.') && open !== null && task_id === open)
