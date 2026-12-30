import { Button, IconButton } from '@brxsys/ui-kit'
import { ArrowLeft, ArrowRight, ChevronsUpDown, GitCommitHorizontal, GitPullRequest, RefreshCw } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, type ReactNode, type RefObject } from 'react'
import { CommitList } from './CommitList'
import { shortId, type Step } from './commits'
import { Connect } from './SentNote'
import type { CommitsView } from './useCommits'

export function CommitBar({ view, popover }: { view: CommitsView; popover: boolean }) {
  const { shown, oldestFirst, isOpen, open, close, pick, step } = view
  const root = useRef<HTMLDivElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  const hasPopover = isOpen && popover && oldestFirst !== null
  useCloseOutside(root, hasPopover, close)

  const pickInPopover = (commit: string | null) => {
    button.current?.focus({ preventScroll: true })
    pick(commit)
  }
  return (
    <div className="commit-bar">
      <div
        ref={root}
        className="commit-picker"
        onKeyDown={(event) => {
          if (event.key !== 'Escape' || !hasPopover) return
          event.stopPropagation()
          button.current?.focus({ preventScroll: true })
          close()
        }}
      >
        <button ref={button} type="button" className="commit-shown" aria-expanded={isOpen} disabled={!oldestFirst} onClick={isOpen ? close : open}>
          <ShownNow view={view} />
          <ChevronsUpDown className="commit-shown-more" aria-hidden />
        </button>
        {hasPopover && (
          <div className="commit-popover" role="group" aria-label="Commits">
            <CommitList oldestFirst={oldestFirst} picked={shown.kind === 'commit' ? shown.commit.id : null} onPick={pickInPopover} />
          </div>
        )}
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

function useCloseOutside(root: RefObject<HTMLElement | null>, isOpen: boolean, close: () => void) {
  useEffect(() => {
    if (!isOpen) return
    const closeWhenOutside = (event: Event) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) close()
    }
    document.addEventListener('pointerdown', closeWhenOutside)
    document.addEventListener('focusin', closeWhenOutside)
    window.addEventListener('blur', close)
    return () => {
      document.removeEventListener('pointerdown', closeWhenOutside)
      document.removeEventListener('focusin', closeWhenOutside)
      window.removeEventListener('blur', close)
    }
  }, [root, isOpen, close])
}
