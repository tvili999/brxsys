import type { Run, RunStep } from '../api'

/** The run and the step picked in the Execution tab, as its address names them. Null follows: the
 * newest run, and the step that's going on in it. */
export type Picked = { run: number | null; step: number | null }

/** Its agent or script is at it, or waits for an answer. */
const isActive = (step: RunStep) => step.status === 'running' || step.status === 'waiting'

/** The step that started last; of those that started together, the later one. */
function lastStarted(steps: RunStep[]): RunStep | null {
  let last: RunStep | null = null
  for (const step of steps) {
    if (step.started_at && (!last?.started_at || step.started_at >= last.started_at)) last = step
  }
  return last
}

/**
 * The step a run shows by itself: the one going on that started last. Between two steps, and after
 * the run, it's the last one that ran, so that a step gives way only once another starts. Before
 * anything started, it's the first in the queue.
 */
export const followedStep = (run: Run): RunStep | null =>
  lastStarted(run.steps.filter(isActive)) ?? lastStarted(run.steps) ?? run.steps[0] ?? null

/** The picked run, or the newest (they're listed newest first). */
export const shownRun = (runs: Run[], picked: Picked): Run | null => runs.find((run) => run.id === picked.run) ?? runs[0] ?? null

/** The picked step, or the one the run shows by itself. */
export const shownStep = (run: Run, picked: Picked): RunStep | null =>
  run.steps.find((step) => step.id === picked.step) ?? followedStep(run)

/** What's picked without a run that isn't the task's, or a step that isn't the run's, e.g. from a
 * mistyped link. The same object when there's nothing to leave out. */
export function knownPick(runs: Run[], picked: Picked): Picked {
  if (picked.run === null) return picked
  const run = runs.find(({ id }) => id === picked.run)
  if (!run) return { run: null, step: null }
  return picked.step === null || run.steps.some(({ id }) => id === picked.step) ? picked : { run: run.id, step: null }
}

/** Picking a run follows it; the newest gives way to one that starts later. */
export const pickRun = (runs: Run[], run: Run): Picked => ({ run: run.id === runs[0]?.id ? null : run.id, step: null })

/** Picking a step keeps it shown, except the one going on that's followed anyway: that follows. */
export const pickStep = (runs: Run[], run: Run, step: RunStep): Picked =>
  isActive(step) && step.id === followedStep(run)?.id ? pickRun(runs, run) : { run: run.id, step: step.id }

/** How a run is, in its card. One that goes on names its step: loops and branches make a count of
 * steps say little. */
export function runLabel(run: Run): string {
  if (run.status !== 'running') return { succeeded: 'Done', failed: 'Failed', stopped: 'Stopped' }[run.status]
  const active = lastStarted(run.steps.filter(isActive))
  if (active) return `Running · ${active.name}`
  const queued = run.steps.find((step) => step.status === 'queued')
  return queued ? `Queued · ${queued.name}` : 'Running'
}

/** What a step has to show: its session, its script's run, or why there's nothing. */
export type StepContent =
  | { kind: 'session'; agent: string; session: number }
  | { kind: 'script'; pkg: string; run: number }
  | { kind: 'queued' | 'unstarted' | 'removed' | 'private' }

/** What to show of a step to the user `me`. Sessions are private to the run's user, so another's
 * isn't asked for. */
export function stepContent(run: Run, step: RunStep, me: string | null): StepContent {
  if (step.kind === 'script') {
    return step.script_package && step.script_run_id !== null
      ? { kind: 'script', pkg: step.script_package, run: step.script_run_id }
      : { kind: 'unstarted' }
  }
  if (step.status === 'queued') return { kind: 'queued' }
  if (step.session_id === null || !step.agent) return { kind: 'unstarted' }
  if (step.session_removed) return { kind: 'removed' }
  if (run.username !== me) return { kind: 'private' }
  return { kind: 'session', agent: step.agent, session: step.session_id }
}

/** Whether a report is folded until it's opened: when it's longer than the three lines left of it. */
export const isLongReport = (text: string) => text.length > 360 || text.split('\n').length > 3
