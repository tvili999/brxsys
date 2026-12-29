import { expect, it } from 'vitest'
import type { BoardEvent, Run, RunStep } from '../api'
import { entryOf, type Known } from './entry'
import { event, known, run, step } from './entryFixtures'

/** An entry as it's read. */
const read = (event: BoardEvent, more?: Partial<Known>) => {
  const { who, text } = entryOf(event, known(more))
  return who + text
}
const says = (kind: string, data: Record<string, unknown>, more?: Partial<Known>) => read(event(kind, data), more)

it('says what happened to the task', () => {
  const texts: [string, Record<string, unknown>, string][] = [
    ['task.created', { column: 'Ideas', column_id: 9, parent_id: null }, 'ann created it in Ideas'],
    ['task.created', { column: 'Ideas', column_id: 9, parent_id: 3 }, 'ann created it in Ideas as a subtask of #3'],
    ['task.moved', { from_board: 1, to_board: 1, from_column: 1, to_column: 9, column: 'Ideas' }, 'ann moved it to Ideas'],
    ['task.moved', { from_board: 1, to_board: 2, from_column: 1, to_column: 9, column: 'Ideas', board: 'Ops' }, 'ann moved it to Ideas on “Ops”'],
    ['task.moved', { from_board: 1, to_board: 1, from_column: 9, to_column: 9, column: 'Ideas' }, 'ann reordered it in Ideas'],
    ['task.updated', { fields: ['title'] }, 'ann edited the title'],
    ['task.updated', { fields: ['title', 'description', 'type'], type: 'Bug' }, 'ann edited its title, description and type'],
    ['task.updated', { fields: ['type'], type: 'Bug' }, 'ann changed its type to Bug'],
    ['task.updated', { fields: ['parent'], parent_id: 3 }, 'ann made it a subtask of #3'],
    ['task.updated', { fields: ['parent'], parent_id: null }, 'ann made it a task of its own'],
    ['task.deleted', {}, 'ann deleted it'],
    ['task.dependency_added', { depends_on: 3 }, 'ann made it wait on #3'],
    ['task.dependency_removed', { depends_on: 3 }, 'ann stopped it waiting on #3'],
    ['task.metadata_set', { name: 'mr', before: null, after: '41' }, 'ann set mr to “41”'],
    ['task.metadata_set', { name: 'mr', before: '41', after: 'x'.repeat(81) }, `ann changed mr from “41” to “${'x'.repeat(80)}…”`],
    ['task.metadata_removed', { name: 'mr', before: '41', after: null }, 'ann removed mr'],
    ['task.unflagged', {}, 'ann cleared the flag'],
    ['attachment.created', { attachment_id: 6, filename: 'a.png' }, 'ann attached “a.png”'],
    ['attachment.deleted', { attachment_id: 6, filename: 'a.png' }, 'ann removed the file “a.png”'],
  ]
  for (const [kind, data, text] of texts) expect(says(kind, data)).toBe(text)
})

it('names the automation for what it did', () => {
  const moved = { from_board: 1, to_board: 1, from_column: 2, to_column: 9, column: 'Review', by_run: 7 }
  expect(says('task.moved', moved)).toBe('Doing automation moved it to Review')
  expect(says('task.moved', moved, { runs: [] })).toBe('Automation moved it to Review')
  expect(says('task.flagged', { run_id: 7, flag: 'no way out' })).toBe('Doing automation flagged it: no way out')
  // The run's own entry says why.
  expect(says('task.flagged', { run_id: 7, flag: 'no way out' }, { runs: [run({ reason: 'no way out' })] })).toBe('Doing automation flagged it')
  const flag = 'Automation didn’t start: the move had no user.'
  expect(says('task.flagged', { flag, reason: 'no_user' })).toBe(flag)
})

it('says how a run went', () => {
  const ended = (status: Run['status'], reason: string) => says('run.ended', { run_id: 7, status }, { runs: [run({ status, reason })] })
  expect(says('run.started', { run_id: 7, column_id: 2 })).toBe('Doing automation started')
  expect(says('run.started', { run_id: 7, column_id: 2, by_hand: true, again: true })).toBe('ann started the Doing automation again')
  expect(says('run.started', { run_id: 7, column_id: 2, by_hand: true, again: false })).toBe('ann started the Doing automation')
  expect(ended('succeeded', 'moved the task to Review')).toBe('Doing automation finished after 40 min')
  expect(ended('failed', 'no way out')).toBe('Doing automation failed after 40 min: no way out')
  expect(ended('stopped', 'stopped by bob')).toBe('Doing automation was stopped by bob')
  expect(ended('stopped', 'the task was moved')).toBe('Doing automation was stopped: the task was moved')
  expect(says('run.sessions_removed', {})).toBe('Automation deleted the sessions of its steps')
})

it('says how a step went', () => {
  const said = (what: string, of: Partial<RunStep> = {}, more = {}) =>
    says('run.step', { run_id: 7, step_id: 70, step: 'Check', what, ...more }, { runs: [run({ steps: [step(70, of)] })] })
  expect(said('started', { status: 'running', ended_at: null })).toBe('Check started and is still going')
  expect(said('started', { status: 'stopped' })).toBe('Check was stopped after 12 min')
  expect(said('unstarted')).toBe('Check couldn’t start')
  expect(said('succeeded')).toBe('Check finished after 12 min')
  expect(said('failed', { round: 2 })).toBe('Check (attempt 2) failed after 12 min')
  expect(said('waiting')).toBe('Check stopped without reporting; it may wait for an answer')
  expect(said('running')).toBe('Check is working again')
  expect(said('nudged', {}, { stopped_on: 'end_turn' })).toBe('Check stopped without reporting and was asked to finish')
  expect(said('nudged', {}, { stopped_on: 'round_limit' })).toBe('Check hit the round limit and was told to go on')
  expect(said('nudged', {}, { stopped_on: 'error', error: 'overloaded' })).toBe('Check stopped on an error (overloaded) and was told to go on')
})

it('falls back to the summary for a kind it doesn’t know, or without the data', () => {
  const kinds = [
    'task.sang',
    'run.sang',
    'task.created',
    'task.moved',
    'task.updated',
    'task.dependency_added',
    'task.metadata_set',
    'task.metadata_removed',
    'task.flagged',
    'attachment.deleted',
    'run.started',
    'run.ended',
    'run.step',
  ]
  for (const kind of kinds) expect(entryOf(event(kind), known()).text).toBe(' the summary')
  expect(says('task.updated', { fields: ['type'] })).toBe('ann the summary')
  expect(entryOf(event('task.moved', null as never), known()).text).toBe(' the summary')
})

it('reads older events with what the page knows', () => {
  expect(says('task.moved', { from_board: 1, to_board: 1, from_column: 2, to_column: 1 })).toBe('ann moved it to To do')
  expect(says('task.moved', { from_board: 1, to_board: 1, from_column: 1, to_column: 2 })).toBe('ann moved it to Doing')
  expect(says('attachment.created', { attachment_id: 5 })).toBe('ann attached “old.png”')
  const old = (summary: string) => event('run.step', { run_id: 7, step_id: 70 }, { summary: `#1: ${summary}` })
  expect(read(old('“Check” succeeded'))).toBe('Check finished after 12 min')
  expect(read(old('started “Check” (session 3)'))).toBe('Check started')
  expect(read(old('couldn\'t start “Check”'))).toBe('Check couldn’t start')
  expect(read(old('“Check” is working again'))).toBe('Doing automation: “Check” is working again')
})

it('says through which session, which only its user can open', () => {
  const data = { fields: ['title'], via: 'agent', session: 3 }
  const mine = entryOf(event('task.updated', data), known())
  expect(mine.session).toEqual({ pkg: 'agent', id: 3, mine: true })
  const others = entryOf(event('task.updated', data), known({ me: 'bob' }))
  expect(others.session).toEqual({ pkg: 'agent', id: 3, mine: false })
  // The summary says it too: once is enough.
  const unknown = entryOf(event('task.sang', { via: 'agent', session: 3 }, { summary: 'sang (via agent session 3)' }), known())
  expect(unknown.text).toBe(' sang')
})
