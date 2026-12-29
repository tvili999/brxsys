import { Button, cx, EmptyState, Pill } from '@brxsys/ui-kit'
import { CirclePause, Clock, LockKeyhole, MessageSquareX, Terminal } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import type { Run, RunStep } from '../api'
import { isLongReport, stepContent, type StepContent } from './shown'
import { SessionFrame } from './SessionFrame'
import { formatDuration, formatMoment } from './times'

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

/** A step: how it went, its report, and its session as the agent's own page. The frame stays the
 * same one from step to step, so nothing here may be keyed by the step above it. */
export function StepView({ run, step, me }: { run: Run; step: RunStep; me: string | null }) {
  const look = STEP_LOOKS[step.status]
  const content = stepContent(run, step, me)
  const times = step.started_at && [formatMoment(step.started_at), step.ended_at && formatDuration(step.started_at, step.ended_at)]
  return (
    <section className="step-view" aria-label={`Step ${step.name}`}>
      <header className="step-view-head">
        <h3>
          {step.name}
          <StepExtras step={step} />
        </h3>
        <Pill tone={look.tone}>{look.label}</Pill>
        {times && <span className="step-view-times">{times.filter(Boolean).join(' · ')}</span>}
      </header>
      {step.ended_at && step.summary.trim() && <Report key={step.id} text={step.summary.trim()} />}
      {content.kind === 'session' ? (
        <SessionFrame key={content.agent} agent={content.agent} session={content.session} title={`The session of ${step.name}`} />
      ) : (
        <NoSession content={content} step={step} owner={run.username} />
      )}
    </section>
  )
}

/** What a finished step reported, folded when it's long. */
function Report({ text }: { text: string }) {
  const [open, setOpen] = useState(false)
  const long = isLongReport(text)
  return (
    <div className="step-report">
      <p className={cx(long && !open && 'step-report--folded')}>{text}</p>
      {long && (
        <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? 'Show less' : 'Show the whole report'}
        </Button>
      )}
    </div>
  )
}

type NoSessionProps = {
  content: Exclude<StepContent, { kind: 'session' }>
  step: RunStep
  owner: string
}

/** Why a step has no session to show, in its place. */
function NoSession({ content, step, owner }: NoSessionProps) {
  switch (content.kind) {
    case 'script':
      return (
        <EmptyState
          icon={<Terminal />}
          title="This step runs a script"
          description="Its output is in the scripts package."
          action={
            <a className="bx-button bx-button--sm" href={`/pages/${content.pkg}/#/runs/${content.run}`} target="_top">
              Open the script’s run {content.run}
            </a>
          }
        />
      )
    case 'queued':
      return <EmptyState icon={<Clock />} title="Waiting for a free agent" description="The step is queued. Its session shows here once it starts." />
    case 'removed':
      return <EmptyState icon={<MessageSquareX />} title="The session was deleted" description="A task’s sessions are deleted when it’s done." />
    case 'private':
      return (
        <EmptyState
          icon={<LockKeyhole />}
          title={`This is ${owner}’s session`}
          description="Sessions are private to the user whose move started the run."
        />
      )
    case 'unstarted':
      return step.ended_at ? (
        <EmptyState icon={<CirclePause />} title="Nothing to show" description="The step ended before it started any work." />
      ) : (
        <EmptyState icon={<Clock />} title="Starting" description="The step is about to start." />
      )
  }
}
