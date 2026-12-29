import { describe, expect, it } from 'vitest'
import type { Run, RunStep } from '../api'
import { followedStep, isLongReport, knownPick, pickRun, pickStep, runLabel, shownRun, shownStep, stepContent } from './shown'

const FOLLOW = { run: null, step: null }

/** A step that started at minute `started` of the hour, or not yet. */
const step = (id: number, status: RunStep['status'], started: number | null, more: Partial<RunStep> = {}): RunStep => ({
  id,
  run_id: 1,
  node_id: id,
  name: `Step ${id}`,
  round: 1,
  kind: 'agent',
  status,
  agent: started === null ? null : 'agent',
  session_id: started === null ? null : id + 100,
  session_removed: false,
  script_package: null,
  script_run_id: null,
  summary: '',
  nudges: 0,
  created_at: '2026-12-01T10:00:00.000Z',
  started_at: started === null ? null : `2026-12-01T10:${String(started).padStart(2, '0')}:00.000Z`,
  ended_at: null,
  ...more,
})

const run = (id: number, status: Run['status'], steps: RunStep[]): Run => ({
  id,
  task_id: 1,
  column_id: 1,
  column_name: 'In progress',
  username: 'alice',
  status,
  reason: '',
  started_at: '2026-12-01T10:00:00.000Z',
  ended_at: null,
  steps,
})

describe('the step a run shows by itself', () => {
  const followed = (status: Run['status'], ...steps: RunStep[]) => followedStep(run(1, status, steps))?.id

  it('is the one running or waiting', () => {
    expect(followed('running', step(1, 'succeeded', 1), step(2, 'running', 5), step(3, 'queued', null))).toBe(2)
    expect(followed('running', step(1, 'succeeded', 1), step(2, 'waiting', 5))).toBe(2)
    // Also when another started later and ended already.
    expect(followed('running', step(1, 'waiting', 1), step(2, 'succeeded', 5))).toBe(1)
  })

  it('is the one that started last with several at once', () => {
    expect(followed('running', step(1, 'running', 9), step(2, 'running', 5))).toBe(1)
    expect(followed('running', step(1, 'running', 5), step(2, 'waiting', 9))).toBe(2)
    expect(followed('running', step(1, 'running', 5), step(2, 'running', 5))).toBe(2)
  })

  it('stays on the last one until the next one starts', () => {
    const ended = step(1, 'succeeded', 1)
    expect(followed('running', ended, step(2, 'queued', null))).toBe(1)
    expect(followed('running', ended, step(2, 'running', 5))).toBe(2)
  })

  it('is the last one after the run, not one that never started', () => {
    expect(followed('succeeded', step(1, 'succeeded', 1), step(2, 'succeeded', 5))).toBe(2)
    expect(followed('stopped', step(1, 'stopped', 1), step(2, 'stopped', null))).toBe(1)
  })

  it('is the first in the queue before any started, and none without steps', () => {
    expect(followed('running', step(1, 'queued', null), step(2, 'queued', null))).toBe(1)
    expect(followed('running')).toBeUndefined()
  })
})

describe('picking', () => {
  const steps = [step(1, 'succeeded', 1), step(2, 'running', 5), step(3, 'running', 7)]
  const newest = run(8, 'running', steps)
  const older = run(7, 'failed', [step(4, 'failed', 1)])
  const runs = [newest, older]

  it('shows the newest run until another is picked', () => {
    expect(shownRun(runs, FOLLOW)).toBe(newest)
    expect(shownRun(runs, { run: 7, step: null })).toBe(older)
    expect(shownRun(runs, { run: 99, step: null })).toBe(newest)
    expect(shownRun([], FOLLOW)).toBeNull()
    expect(pickRun(runs, older)).toEqual({ run: 7, step: null })
    expect(pickRun(runs, newest)).toEqual(FOLLOW)
  })

  it('keeps a picked step while the run goes on', () => {
    const picked = pickStep(runs, newest, steps[0])
    expect(picked).toEqual({ run: 8, step: 1 })
    expect(shownStep(newest, picked)?.id).toBe(1)
    expect(shownStep(run(8, 'running', [...steps, step(5, 'running', 9)]), picked)?.id).toBe(1)
  })

  it('follows again once the running step is picked', () => {
    expect(pickStep(runs, newest, steps[2])).toEqual(FOLLOW)
    // The other one that runs isn't the one followed: it has to be named.
    expect(pickStep(runs, newest, steps[1])).toEqual({ run: 8, step: 2 })
  })

  it('names an ended step also when it is the one shown', () => {
    const between = run(8, 'running', [step(1, 'succeeded', 1), step(2, 'queued', null)])
    expect(pickStep([between], between, between.steps[0])).toEqual({ run: 8, step: 1 })
  })

  it("leaves out a run or step that isn't there", () => {
    expect(knownPick(runs, { run: 99, step: 1 })).toEqual(FOLLOW)
    expect(knownPick([], { run: 99, step: null })).toEqual(FOLLOW)
    expect(knownPick(runs, { run: 7, step: 1 })).toEqual({ run: 7, step: null })
    for (const fine of [FOLLOW, { run: 7, step: null }, { run: 7, step: 4 }]) expect(knownPick(runs, fine)).toBe(fine)
  })

  it("follows when the step isn't the run's", () => {
    expect(shownStep(newest, { run: 8, step: 4 })?.id).toBe(3)
  })
})

it("names a running run's step in its card", () => {
  expect(runLabel(run(1, 'running', [step(1, 'succeeded', 1), step(2, 'waiting', 5)]))).toBe('Running · Step 2')
  expect(runLabel(run(1, 'running', [step(1, 'succeeded', 1), step(2, 'queued', null)]))).toBe('Queued · Step 2')
  expect(runLabel(run(1, 'running', []))).toBe('Running')
  expect(runLabel(run(1, 'succeeded', [step(1, 'succeeded', 1)]))).toBe('Done')
})

describe('what a step has to show', () => {
  const kind = (of: RunStep, me: string | null = 'alice') => stepContent(run(1, 'running', [of]), of, me)

  it("is its session, for the run's user only", () => {
    expect(kind(step(1, 'running', 1))).toEqual({ kind: 'session', agent: 'agent', session: 101 })
    expect(kind(step(1, 'running', 1), 'bob')).toEqual({ kind: 'private' })
    expect(kind(step(1, 'running', 1), null)).toEqual({ kind: 'private' })
  })

  it('is why there is none', () => {
    expect(kind(step(1, 'queued', null))).toEqual({ kind: 'queued' })
    expect(kind(step(1, 'stopped', null))).toEqual({ kind: 'unstarted' })
    expect(kind(step(1, 'failed', 1, { session_id: null }))).toEqual({ kind: 'unstarted' })
    expect(kind(step(1, 'succeeded', 1, { session_removed: true }))).toEqual({ kind: 'removed' })
    expect(kind(step(1, 'succeeded', 1, { session_removed: true }), 'bob')).toEqual({ kind: 'removed' })
  })

  it("is a script step's run", () => {
    const script = { kind: 'script', agent: null, session_id: null, script_package: 'scripts' } as const
    expect(kind(step(1, 'running', 1, { ...script, script_run_id: 6 }))).toEqual({ kind: 'script', pkg: 'scripts', run: 6 })
    expect(kind(step(1, 'running', 1, script))).toEqual({ kind: 'unstarted' })
  })
})

it('folds long reports', () => {
  expect(isLongReport('Built it.\nTests pass.')).toBe(false)
  expect(isLongReport('word '.repeat(80))).toBe(true)
  expect(isLongReport('a\nb\nc\nd')).toBe(true)
})
