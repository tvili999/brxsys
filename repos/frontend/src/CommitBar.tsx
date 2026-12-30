import { Button, IconButton } from '@brxsys/ui-kit'
import { ArrowLeft, ArrowRight, GitCommitHorizontal, GitPullRequest, RefreshCw } from '@brxsys/ui-kit/icons'
import type { ReactNode } from 'react'
import { shortId, type Step } from './commits'
import { Connect } from './SentNote'
import type { CommitsView } from './useCommits'

export function CommitBar({ view }: { view: CommitsView }) {
  const { pick, step } = view
  return (
    <div className="commit-bar">
      <div className="commit-picker commit-shown">
        <ShownNow view={view} />
      </div>
      <StepButton label="Previous commit" icon={<ArrowLeft />} step={step(-1)} onStep={pick} />
      <StepButton label="Next commit" icon={<ArrowRight />} step={step(1)} onStep={pick} />
    </div>
  )
}

function ShownNow({ view: { shown, oldestFirst } }: { view: CommitsView }) {
  if (shown.kind === 'commit') {
    return (
      <>
        <GitCommitHorizontal aria-hidden />
        <strong>
          Commit {shown.number} of {oldestFirst?.length}
        </strong>
      </>
    )
  }
  return (
    <>
      <GitPullRequest aria-hidden />
      <strong>{shown.kind === 'waiting' ? 'One commit' : 'All changes'}</strong>
      {oldestFirst && <span className="commit-shown-count">{countCommits(oldestFirst.length)}</span>}
    </>
  )
}

const countCommits = (count: number) => `${count} ${count === 1 ? 'commit' : 'commits'}`

function StepButton({ label, icon, step, onStep }: { label: string; icon: ReactNode; step: Step | null; onStep: (commit: string | null) => void }) {
  return (
    <IconButton variant="ghost" className="commit-step" label={label} icon={icon} aria-disabled={step === null} onClick={() => step && onStep(step.to)} />
  )
}

export function CommitNotes({ view: { shown, problem, loadAgain } }: { view: CommitsView }) {
  return (
    <div role="status">
      {shown.kind === 'gone' && (
        <p className="commit-note">
          The commit <code>{shortId(shown.id)}</code> isn’t in this merge request any more. These are all the changes.
        </p>
      )}
      {problem && (
        <div className="commit-note">
          <span>The commits can’t be shown. {problem.said}</span>
          {problem.connect ? (
            <Connect page={problem.connect} />
          ) : (
            <Button size="sm" icon={<RefreshCw />} onClick={loadAgain}>
              Try again
            </Button>
          )}
        </div>
      )}
    </div>
  )
}
