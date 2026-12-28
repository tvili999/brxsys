import { describe, expect, it } from 'vitest'
import type { NodeConfig, NodeKind, Run, RunPipeline, RunStep } from '../api'
import { attemptsOf, moveFailed, pathOf, spokenStep, stateLabel } from './pipelineRun'

const at = (minute: number) => new Date(Date.UTC(2026, 11, 1, 10, minute)).toISOString()

let ids = 0
/** A step of a node, from one minute to another. */
const step = (node: number, status: RunStep['status'], from: number | null = null, to: number | null = null, more: Partial<RunStep> = {}): RunStep => ({
  id: ++ids,
  run_id: 1,
  node_id: node,
  name: `n${node}`,
  round: 1,
  kind: 'agent',
  status,
  agent: 'agent',
  session_id: from === null ? null : 7,
  session_removed: false,
  script_package: null,
  script_run_id: null,
  summary: '',
  nudges: 0,
  created_at: at(0),
  started_at: from === null ? null : at(from),
  ended_at: to === null ? null : at(to),
  ...more,
})

const run = (status: Run['status'], ...steps: RunStep[]): Run => ({
  id: 1,
  task_id: 1,
  column_id: 1,
  column_name: 'In progress',
  username: 'alice',
  status,
  reason: '',
  started_at: at(0),
  ended_at: null,
  steps,
})

/** A pipeline from `id: kind` and links like `2 success 3`. */
const pipeline = (kinds: Record<number, NodeKind | 'any' | 'all'>, ...links: string[]): RunPipeline => ({
  nodes: Object.entries(kinds).map(([id, kind]) => {
    const join = kind === 'any' || kind === 'all'
    const config: NodeConfig = join ? { mode: kind } : {}
    return { id: Number(id), kind: join ? 'join' : kind, name: `n${id}`, x: 0, y: 0, config, target_column_id: null }
  }),
  edges: links.map((link) => {
    const [from, port, to] = link.split(' ')
    return { from: Number(from), port, to: Number(to) }
  }),
})

const taken = (of: Run, by: RunPipeline) => [...pathOf(of, by).links].sort()
const reached = (of: Run, by: RunPipeline) => [...pathOf(of, by).reached].sort()

describe("a step's state", () => {
  it('is said with how long it took or has been working', () => {
    expect(stateLabel(null)).toBe('Not started')
    expect(stateLabel(step(1, 'queued'))).toBe('Queued')
    expect(stateLabel(step(1, 'running', 5), at(26))).toBe('Working · 21 min')
    expect(stateLabel(step(1, 'waiting', 5), at(26))).toBe('Needs answer')
    expect(stateLabel(step(1, 'succeeded', 5, 23))).toBe('Done · 18 min')
    expect(stateLabel(step(1, 'failed', 5, 23))).toBe('Failed')
    expect(stateLabel(step(1, 'stopped', null, 23))).toBe('Stopped')
  })

  it('is in its name for screen readers, by the latest attempt', () => {
    expect(spokenStep('Merge', [])).toBe('Merge, not started')
    expect(spokenStep('Check', [step(1, 'failed', 1, 2), step(1, 'succeeded', 3, 9)])).toBe('Check, done in 6 min, 2 attempts')
    expect(spokenStep('Check', [step(1, 'running', 1)])).toBe('Check, working')
    expect(spokenStep('Check', [step(1, 'waiting', 1)])).toBe('Check, waits for an answer')
  })

  it("has the node's own attempts", () => {
    const steps = [step(2, 'failed', 1, 2), step(3, 'succeeded', 3, 4), step(2, 'running', 5)]
    expect(attemptsOf(run('running', ...steps), 2)).toEqual([steps[0], steps[2]])
    expect(attemptsOf(run('running', ...steps), 4)).toEqual([])
  })
})

it('tells a move that failed from one that ended a failed run', () => {
  expect(moveFailed({ ...run('failed'), reason: 'a move had no column to move to' })).toBe(true)
  expect(moveFailed({ ...run('failed'), reason: 'moved the task to Todo' })).toBe(false)
  expect(moveFailed(run('succeeded'))).toBe(false)
})

describe('the links a run took', () => {
  // start 1 → build 2 → any 3 → check 4 → move 6; check fails → fixer 5 → 3.
  const loop = pipeline(
    { 1: 'start', 2: 'agent', 3: 'any', 4: 'agent', 5: 'agent', 6: 'move', 7: 'fail' },
    '1 next 2',
    '2 success 3',
    '2 failure 7',
    '3 next 4',
    '4 success 6',
    '4 failure 5',
    '5 success 3',
  )

  it('go as far as the run', () => {
    expect(taken(run('running'), loop)).toEqual([])
    expect(taken(run('running', step(2, 'running', 1)), loop)).toEqual(['1:next>2'])
    const checking = run('running', step(2, 'succeeded', 1, 2), step(4, 'queued'))
    expect(taken(checking, loop)).toEqual(['1:next>2', '2:success>3', '3:next>4'])
    expect(reached(checking, loop)).toEqual([3])
  })

  it('include both outputs of a step that failed, then passed', () => {
    const steps = [step(2, 'succeeded', 1, 2), step(4, 'failed', 2, 3), step(5, 'succeeded', 3, 4), step(4, 'succeeded', 4, 5)]
    const done = run('succeeded', ...steps)
    expect(taken(done, loop)).toEqual(['1:next>2', '2:success>3', '3:next>4', '4:failure>5', '4:success>6', '5:success>3'])
    expect(reached(done, loop)).toEqual([3, 6])
  })

  it('end at a flag', () => {
    const failed = run('failed', step(2, 'failed', 1, 2))
    expect(taken(failed, loop)).toEqual(['1:next>2', '2:failure>7'])
    expect(reached(failed, loop)).toEqual([7])
  })

  it('leave out what a step that was stopped, or never got its agent, would have gone on to', () => {
    expect(taken(run('stopped', step(2, 'stopped', 1, 2)), loop)).toEqual(['1:next>2'])
    expect(taken(run('failed', step(2, 'failed', 1, 1, { session_id: null })), loop)).toEqual(['1:next>2'])
  })

  it("follow a script's failure, also when it couldn't start", () => {
    const script = { kind: 'script', session_id: null, agent: null } as const
    const steps = pipeline({ 1: 'start', 2: 'script', 3: 'agent' }, '1 next 2', '2 failure 3')
    expect(taken(run('running', step(2, 'failed', 1, 1, script), step(3, 'running', 2)), steps)).toEqual(['1:next>2', '2:failure>3'])
  })

  // Parallel steps 2 and 3, joined by 4 before 5.
  const parallel = (mode: 'any' | 'all') =>
    pipeline({ 1: 'start', 2: 'agent', 3: 'agent', 4: mode, 5: 'agent' }, '1 next 2', '1 next 3', '2 success 4', '3 success 4', '4 next 5')

  it('go through an "all" join once every link has arrived', () => {
    const half = run('running', step(2, 'succeeded', 1, 2), step(3, 'running', 1))
    expect(taken(half, parallel('all'))).toEqual(['1:next>2', '1:next>3', '2:success>4'])
    expect(reached(half, parallel('all'))).toEqual([])
    const both = run('running', step(2, 'succeeded', 1, 2), step(3, 'succeeded', 1, 3), step(5, 'running', 3))
    expect(taken(both, parallel('all'))).toEqual(['1:next>2', '1:next>3', '2:success>4', '3:success>4', '4:next>5'])
  })

  it('go through an "any" join at the first', () => {
    const half = run('running', step(2, 'succeeded', 1, 2), step(3, 'running', 1), step(5, 'running', 2))
    expect(taken(half, parallel('any'))).toEqual(['1:next>2', '1:next>3', '2:success>4', '4:next>5'])
    // The other arrives without going on again.
    const both = run('succeeded', step(2, 'succeeded', 1, 2), step(3, 'succeeded', 1, 4), step(5, 'succeeded', 2, 3))
    expect(taken(both, parallel('any'))).toEqual(['1:next>2', '1:next>3', '2:success>4', '3:success>4', '4:next>5'])
  })

  it('stop where a step was out of rounds', () => {
    // The check may run once: the fixer's link leads to it, and the run ends before the other move.
    const graph = pipeline(
      { 1: 'start', 2: 'any', 3: 'agent', 4: 'agent', 5: 'move' },
      '1 next 2',
      '2 next 3',
      '3 failure 4',
      '4 success 2',
      '4 success 5',
    )
    const out = run('failed', step(3, 'failed', 1, 2), step(4, 'succeeded', 2, 3))
    expect(taken(out, graph)).toEqual(['1:next>2', '2:next>3', '3:failure>4', '4:success>2'])
    expect(reached(out, graph)).toEqual([2])
  })

  it('stop at the first end', () => {
    const graph = pipeline({ 1: 'start', 2: 'agent', 3: 'move', 4: 'agent' }, '1 next 2', '2 success 3', '2 success 4')
    expect(taken(run('succeeded', step(2, 'succeeded', 1, 2)), graph)).toEqual(['1:next>2', '2:success>3'])
  })
})
