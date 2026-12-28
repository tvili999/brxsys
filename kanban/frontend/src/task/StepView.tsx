import { SquareArrowOutUpRight, Terminal } from '@brxsys/ui-kit/icons'
import type { RunStep } from '../api'

export const STEP_LOOKS = {
  queued: { tone: 'neutral', label: 'Queued' },
  running: { tone: 'blue', label: 'Running' },
  waiting: { tone: 'peach', label: 'Waiting' },
  succeeded: { tone: 'green', label: 'Done' },
  failed: { tone: 'rose', label: 'Failed' },
  stopped: { tone: 'neutral', label: 'Stopped' },
} as const

/** What the step's name goes with: its round when it's not the first, and the watchdog's nudges. */
export function StepExtras({ step }: { step: RunStep }) {
  return (
    <>
      {step.round > 1 && <span className="step-extra"> · round {step.round}</span>}
      {step.nudges > 0 && (
        <span className="step-extra" title="The watchdog told it to go on after it stopped without reporting">
          {' '}
          · {step.nudges} {step.nudges === 1 ? 'nudge' : 'nudges'}
        </span>
      )}
    </>
  )
}

/** A step's session or script run, as a link, and its report. */
export function StepView({ step }: { step: RunStep }) {
  const session = step.session_id !== null && step.agent && !step.session_removed
  const script = step.script_package && step.script_run_id !== null
  return (
    <section className="step-view" aria-label={`Step ${step.name}`}>
      {session && (
        <a className="step-session" href={`/pages/${step.agent}/#${step.session_id}`} target="_top">
          <SquareArrowOutUpRight aria-hidden />
          Session {step.session_id}
        </a>
      )}
      {script && (
        <a className="step-session" href={`/pages/${step.script_package}/#/runs/${step.script_run_id}`} target="_top">
          <Terminal aria-hidden />
          The script’s run {step.script_run_id}
        </a>
      )}
      {step.summary && <p className="step-summary">{step.summary}</p>}
    </section>
  )
}
