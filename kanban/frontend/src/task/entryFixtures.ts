// What the tests of the Activity tab's entries make them from.
import type { BoardEvent, Run, RunStep } from '../api'
import type { Known } from './entry'

export const at = (minute: number) => new Date(2026, 0, 5, 10, minute).toISOString()

export const step = (id: number, more: Partial<RunStep> = {}): RunStep => ({
  id,
  run_id: 7,
  node_id: 1,
  name: 'Check',
  round: 1,
  kind: 'agent',
  status: 'succeeded',
  agent: 'agent',
  session_id: 1,
  session_removed: false,
  script_package: null,
  script_run_id: null,
  summary: '',
  nudges: 0,
  created_at: at(0),
  started_at: at(0),
  ended_at: at(12),
  ...more,
})
export const run = (more: Partial<Run> = {}): Run => ({
  id: 7,
  task_id: 1,
  column_id: 2,
  column_name: 'Doing',
  username: 'ann',
  status: 'succeeded',
  reason: 'moved the task to Review',
  started_at: at(0),
  ended_at: at(40),
  steps: [step(70)],
  ...more,
})
export const known = (more: Partial<Known> = {}): Known => ({
  runs: [run()],
  columns: [{ id: 1, name: 'To do' }],
  attachments: [{ id: 5, filename: 'old.png' }],
  me: 'ann',
  ...more,
})
let ids = 1000
/** Leaves ids out, as other tasks' events do. */
export const skipIds = (count: number) => {
  ids -= count
}
/** An event; each one made is older than the last. */
export const event = (kind: string, data: Record<string, unknown> = {}, more: Partial<BoardEvent> = {}): BoardEvent => ({
  id: ids--,
  board_id: 1,
  task_id: 1,
  kind,
  summary: 'the summary',
  data,
  actor: 'ann',
  at: at(30),
  ...more,
})
