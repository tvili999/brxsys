import { Button, formatTimeAgo, IconButton } from '@brxsys/ui-kit'
import { GitMerge, RefreshCw, TriangleAlert, X } from '@brxsys/ui-kit/icons'
import { useEffect, useRef } from 'react'
import type { Review } from './contract'
import { isBusy } from './merger'
import { reasonOf, type Reason } from './merging'
import { Connect } from './SentNote'
import type { MergingView } from './useMerging'

const REASON_ID = 'merge-reason'

type Shown = { view: MergingView; review: Review; service: string }

function offered({ view: { known, isMerged }, review }: Shown) {
  if (!known?.may_merge || isMerged || known.state === 'closed' || review.state === 'closed') return null
  return known.blocked?.why === 'behind' || known.blocked?.why === 'rebasing' ? 'rebase' : 'merge'
}

function shownReason({ view, review, service }: Shown): Reason | null {
  return view.known && offered({ view, review, service }) ? reasonOf(view.known, review.target_branch, service) : null
}

export function MergeControls({ view, review, service, hasRoom }: Shown & { hasRoom: boolean }) {
  const { known, step, isMerged, ask, rebase } = view
  const offer = offered({ view, review, service })
  const reason = shownReason({ view, review, service })
  const isRebasing = step?.kind === 'rebasing' || known?.blocked?.why === 'rebasing'
  const isMerging = isBusy(step) && !isRebasing
  const isOff = offer === 'rebase' ? isRebasing : reason !== null || isMerging
  return (
    <div className="merge-controls">
      <span role="status">{hasRoom && reason && !reason.isLong && <ReasonText reason={reason} />}</span>
      {hasRoom && isMerged && known?.merged && <MergedNote merged={known.merged} />}
      {offer === 'rebase' && (
        <Button
          variant="primary"
          className="merge-button"
          icon={isRebasing ? <span className="bx-spinner" aria-hidden /> : <RefreshCw />}
          aria-disabled={isOff}
          aria-busy={isRebasing}
          aria-describedby={REASON_ID}
          onClick={() => !isOff && rebase()}
        >
          {isRebasing ? 'Rebasing' : 'Rebase'}
        </Button>
      )}
      {offer === 'merge' && (
        <Button
          variant="primary"
          className="merge-button"
          icon={isMerging ? <span className="bx-spinner" aria-hidden /> : <GitMerge />}
          aria-disabled={isOff}
          aria-describedby={reason ? REASON_ID : undefined}
          onClick={() => !isOff && ask()}
        >
          Merge
        </Button>
      )}
    </div>
  )
}

export function MergeNotes({ view, review, service, hasRoom }: Shown & { hasRoom: boolean }) {
  const { known, step, isMerged, problem, merger } = view
  const reason = shownReason({ view, review, service })
  const isBelow = reason && (reason.isLong || !hasRoom)
  return (
    <div className="merge-notes" role="status">
      {isBelow && <ReasonText reason={reason} />}
      {!hasRoom && isMerged && known?.merged && <MergedNote merged={known.merged} />}
      {problem && review.state !== 'closed' && review.state !== 'merged' && (
        <div className="merge-note">
          <span className="merge-note-said">It isn’t known whether this can be merged. {problem.said}</span>
          <Connect page={problem.connect} />
          {!problem.connect && (
            <Button size="sm" onClick={() => void merger.refresh()}>
              Look again
            </Button>
          )}
        </div>
      )}
      {step?.kind === 'rebase-failed' && (
        <div className="merge-note merge-note--failed">
          <TriangleAlert aria-hidden />
          <span className="merge-note-said">The rebase didn’t work. {step.said}</span>
          <Connect page={step.connect} />
          <IconButton size="sm" variant="ghost" icon={<X />} label="Dismiss" onClick={() => merger.forget()} />
        </div>
      )}
    </div>
  )
}

function ReasonText({ reason: { text, tone, link } }: { reason: Reason }) {
  const className = `merge-reason merge-reason--${tone}`
  if (!link) {
    return (
      <span id={REASON_ID} className={className}>
        {text}
      </span>
    )
  }
  return (
    <a id={REASON_ID} className={className} href={link} target="_blank" rel="noreferrer">
      {text}
    </a>
  )
}

function MergedNote({ merged }: { merged: { by: string; at: string } }) {
  const note = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    const frame = requestAnimationFrame(() => {
      const focused = document.activeElement
      if (focused === document.body || !focused?.checkVisibility()) note.current?.focus({ preventScroll: true })
    })
    return () => cancelAnimationFrame(frame)
  }, [])
  const when = Number.isNaN(Date.parse(merged.at)) ? null : formatTimeAgo(merged.at)
  return (
    <span ref={note} tabIndex={-1} className="merge-reason merge-reason--neutral">
      Merged by {merged.by}
      {when && `, ${when}`}
    </span>
  )
}
