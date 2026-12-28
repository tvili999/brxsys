import { Button, cx, formatTimeAgo, Pill } from '@brxsys/ui-kit'
import { SquareArrowOutUpRight, Terminal } from '@brxsys/ui-kit/icons'
import type { Run, RunStep } from '../api'
import { Section } from './parts'

/** The task's automation runs; nothing when it never had one. */
export function Runs({ runs, onStop }: { runs: Run[]; onStop: (run: number) => void }) {
  if (!runs.length) return null
  return (
    <Section className="task-section--runs" title="Automation runs" count={`${runs.length}`}>
      <ul className="runs">
        {runs.map((run) => (
          <li key={run.id}>
            <RunItem run={run} onStop={() => onStop(run.id)} />
          </li>
        ))}
      </ul>
    </Section>
  )
}

const runTone = { running: 'blue', succeeded: 'green', failed: 'rose', stopped: 'neutral' } as const
const stepTone = { ...runTone, queued: 'neutral', waiting: 'peach' } as const

/** A run: how it went, and its steps with their sessions. */
function RunItem({ run, onStop }: { run: Run; onStop: () => void }) {
  return (
    <div className={cx('run', `run--${run.status}`)} aria-label={`Run ${run.id}`}>
      <div className="run-head">
        <Pill tone={runTone[run.status]}>{run.status}</Pill>
        <span className="run-title">
          Run {run.id} · {run.column_name}
        </span>
        <span className="run-when">
          {run.username} · {formatTimeAgo(run.started_at)}
        </span>
        {run.status === 'running' && (
          <Button size="sm" variant="ghost" onClick={onStop}>
            Stop
          </Button>
        )}
      </div>
      {run.reason && run.status !== 'running' && <p className="run-reason">{run.reason}</p>}
      {run.steps.length > 0 && (
        <ol className="run-steps">
          {run.steps.map((step) => (
            <li key={step.id}>
              <StepRow step={step} />
            </li>
          ))}
        </ol>
      )}
    </div>
  )
}

function StepRow({ step }: { step: RunStep }) {
  const session =
    step.session_id !== null && step.agent && !step.session_removed ? `/pages/${step.agent}/#${step.session_id}` : null
  // A script step has a run in the scripts package rather than a session.
  const scriptRun = step.kind === 'script' && step.script_package && step.script_run_id !== null ? `/pages/${step.script_package}/#/runs/${step.script_run_id}` : null
  return (
    <div className="run-step">
      <span className={cx('step-dot', `bx-tone-${stepTone[step.status]}`)} aria-hidden />
      <span className="step-name">
        {step.name}
        {step.round > 1 && <span className="step-round"> · round {step.round}</span>}
        {step.nudges > 0 && (
          <span className="step-round" title="The watchdog told it to go on after it stopped without reporting">
            {' '}
            · {step.nudges} {step.nudges === 1 ? 'nudge' : 'nudges'}
          </span>
        )}
      </span>
      <span className="step-status">{step.status}</span>
      {session ? (
        <a className="step-session" href={session} target="_top" title={`Open session ${step.session_id}`}>
          <SquareArrowOutUpRight aria-hidden />
          {step.session_id}
        </a>
      ) : (
        step.session_id !== null && <span className="step-session step-session--gone">{step.session_id}</span>
      )}
      {scriptRun && (
        <a className="step-session" href={scriptRun} target="_top" title={`Open the script's run ${step.script_run_id}`}>
          <Terminal aria-hidden />
          {step.script_run_id}
        </a>
      )}
      {step.summary && <p className="step-summary">{step.summary}</p>}
    </div>
  )
}
