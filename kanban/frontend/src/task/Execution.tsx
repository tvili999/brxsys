import { Button, cx } from '@brxsys/ui-kit'
import { Check, LoaderCircle, Square, X } from '@brxsys/ui-kit/icons'
import { useEffect, useRef } from 'react'
import type { Run, RunStep } from '../api'
import { attemptsOf } from './pipelineRun'
import { pickRun, pickStep, runLabel, shownRun, shownStep, type Picked } from './shown'
import { STEP_LOOKS } from './stepLooks'
import { StepView } from './StepView'
import { formatMoment } from './times'

type Props = {
  /** Newest first. */
  runs: Run[]
  me: string | null
  picked: Picked
  onPick: (picked: Picked) => void
  onStop: (run: number) => void
}

/** The task's automation runs: a card for each, and of the one shown its steps and one step's session. */
export function Execution({ runs, me, picked, onPick, onStop }: Props) {
  // While the user's token is asked for again there's none for a moment: the session stays.
  const known = useRef(me)
  if (me !== null) known.current = me

  const run = shownRun(runs, picked)
  if (!run) return <p className="muted">Nothing has run for this task yet.</p>
  const step = shownStep(run, picked)
  const pick = (of: RunStep) => onPick(pickStep(runs, run, of))
  return (
    <>
      <RunCards runs={runs} shown={run} onPick={(next) => onPick(pickRun(runs, next))} />
      <div className="run-head">
        <span className="run-title">
          Run {run.id} · {run.username}
        </span>
        {run.status === 'running' && (
          <Button size="sm" variant="ghost" icon={<Square />} onClick={() => onStop(run.id)}>
            Stop run
          </Button>
        )}
      </div>
      {run.reason && (run.status === 'failed' || run.status === 'stopped') && <p className="run-reason">{run.reason}</p>}
      {run.steps.length > 0 && (
        <ol className="run-steps" aria-label="Steps">
          {run.steps.map((of) => (
            <li key={of.id}>
              <button type="button" className="run-step" aria-pressed={of.id === step?.id} onClick={() => pick(of)}>
                <span className={cx('step-dot', `bx-tone-${STEP_LOOKS[of.status].tone}`)} aria-hidden />
                <span className="step-name">
                  {of.name}
                  {of.round > 1 && <span className="step-extra"> · round {of.round}</span>}
                </span>
                <span className="step-status">{STEP_LOOKS[of.status].label}</span>
              </button>
            </li>
          ))}
        </ol>
      )}
      {step && <StepView run={run} step={step} attempts={attemptsOf(run, step.node_id)} onPick={pick} me={known.current} />}
    </>
  )
}

const RUN_LOOKS = {
  running: { tone: 'blue', Icon: LoaderCircle },
  succeeded: { tone: 'green', Icon: Check },
  failed: { tone: 'rose', Icon: X },
  stopped: { tone: 'neutral', Icon: Square },
} as const

function RunCards({ runs, shown, onPick }: { runs: Run[]; shown: Run; onPick: (run: Run) => void }) {
  const list = useRef<HTMLUListElement>(null)
  // The one shown may be off to the side, e.g. an older one from a link. Only the list scrolls to
  // it: `scrollIntoView` would move the page too.
  useEffect(() => {
    const card = list.current?.querySelector('[aria-pressed="true"]')
    if (!list.current || !card) return
    const view = list.current.getBoundingClientRect()
    const box = card.getBoundingClientRect()
    if (box.left < view.left) list.current.scrollLeft += box.left - view.left
    else if (box.right > view.right) list.current.scrollLeft += box.right - view.right
  }, [shown.id])
  return (
    <ul className="run-cards" aria-label="Runs, newest first" ref={list}>
      {runs.map((run) => {
        const { tone, Icon } = RUN_LOOKS[run.status]
        return (
          <li key={run.id}>
            <button type="button" className="run-card" aria-pressed={run.id === shown.id} onClick={() => onPick(run)}>
              <span className="run-card-column">{run.column_name}</span>
              <span className={cx('run-card-status', `bx-tone-${tone}`)}>
                <Icon className={cx(run.status === 'running' && 'run-card-spin')} aria-hidden />
                <span>{runLabel(run)}</span>
              </span>
              <time dateTime={run.started_at}>{formatMoment(run.started_at)}</time>
            </button>
          </li>
        )
      })}
    </ul>
  )
}
