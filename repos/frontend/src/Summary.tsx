import { Pill } from '@brxsys/ui-kit'
import { ArrowRight, ExternalLink, GitBranch } from '@brxsys/ui-kit/icons'
import type { Files, Review, ReviewState } from './contract'
import { countLines } from './files'
import { LineCounts } from './LineCounts'
import { MergeControls, MergeNotes } from './MergeControls'
import { Switch } from './Switch'
import type { Layout } from './useLayout'
import type { MergingView } from './useMerging'

const STATES = {
  open: { label: 'Open', tone: 'green' },
  draft: { label: 'Draft', tone: 'neutral' },
  merged: { label: 'Merged', tone: 'accent' },
  closed: { label: 'Closed', tone: 'rose' },
} as const satisfies Record<ReviewState, unknown>

type SummaryProps = {
  review: Review
  files: Files | null
  providerName: string
  merging: MergingView
  small: boolean
  titled: boolean
  /** Null when there's nothing to choose. */
  layout: Layout | null
  onLayout: (layout: Layout) => void
}

/** What the merge request is, in a line. */
export function Summary({ review, files, providerName, merging, small, titled, layout, onLayout }: SummaryProps) {
  const { label, tone } = STATES[merging.isMerged ? 'merged' : review.state]
  return (
    <header className="summary">
      {titled && (
        <div className="summary-title">
          <h2 className="bx-h2">{review.title}</h2>
          <span className="bx-muted bx-small">by {review.author}</span>
        </div>
      )}
      <div className="summary-line">
        <strong className="summary-number">{review.number}</strong>
        <Pill tone={tone} className="small-pill">
          {label}
        </Pill>
        <span className="summary-branches">
          <GitBranch aria-hidden />
          <Branch name={review.source_branch} label="From" />
          <ArrowRight aria-hidden />
          <Branch name={review.target_branch} label="to" />
          {files && <span aria-hidden>·</span>}
        </span>
        {files && <FilesCount files={files} />}
        <a className="summary-link" href={review.url} target="_blank" rel="noreferrer">
          <ExternalLink aria-hidden />
          <span>Open in {providerName}</span>
        </a>
        {layout && (
          <Switch
            label="How the changes are laid out"
            value={layout}
            options={[
              { value: 'unified', label: 'Unified' },
              { value: 'split', label: 'Split' },
            ]}
            onChange={onLayout}
          />
        )}
        <MergeControls view={merging} review={review} service={providerName} hasRoom={!small} />
      </div>
      <MergeNotes view={merging} review={review} service={providerName} hasRoom={!small} />
    </header>
  )
}

function FilesCount({ files: { files, incomplete } }: { files: Files }) {
  return (
    <>
      <span className="summary-count">
        {files.length}
        {incomplete && '+'} {files.length === 1 && !incomplete ? 'file' : 'files'}
      </span>
      <LineCounts {...countLines(files)} />
    </>
  )
}

function Branch({ name, label }: { name: string; label: string }) {
  return (
    <>
      <span className="bx-visually-hidden">{label} </span>
      <code title={name}>{name}</code>
    </>
  )
}
