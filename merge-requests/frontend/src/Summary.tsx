import { Pill } from '@brxsys/ui-kit'
import { ArrowRight, ExternalLink, GitBranch } from '@brxsys/ui-kit/icons'
import type { Files, Review, ReviewState } from './contract'
import { countLines } from './files'
import { LineCounts } from './LineCounts'
import type { Layout } from './useLayout'

const STATES = {
  open: { label: 'Open', tone: 'green' },
  draft: { label: 'Draft', tone: 'neutral' },
  merged: { label: 'Merged', tone: 'accent' },
  closed: { label: 'Closed', tone: 'rose' },
} as const satisfies Record<ReviewState, unknown>

type SummaryProps = {
  review: Review
  files: Files
  providerName: string
  titled: boolean
  /** Null when there's nothing to choose. */
  layout: Layout | null
  onLayout: (layout: Layout) => void
}

/** What the merge request is, in a line. */
export function Summary({ review, files, providerName, titled, layout, onLayout }: SummaryProps) {
  const { label, tone } = STATES[review.state]
  const count = files.files.length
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
          <span aria-hidden>·</span>
        </span>
        <span className="summary-count">
          {count}
          {files.incomplete && '+'} {count === 1 && !files.incomplete ? 'file' : 'files'}
        </span>
        <LineCounts {...countLines(files.files)} />
        <a className="summary-link" href={review.url} target="_blank" rel="noreferrer">
          <ExternalLink aria-hidden />
          <span>Open in {providerName}</span>
        </a>
        {layout && <LayoutSwitch layout={layout} onChange={onLayout} />}
      </div>
    </header>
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

function LayoutSwitch({ layout, onChange }: { layout: Layout; onChange: (layout: Layout) => void }) {
  const option = (value: Layout, label: string) => (
    <button type="button" className="switch-option" aria-pressed={layout === value} onClick={() => onChange(value)}>
      {label}
    </button>
  )
  return (
    <div className="switch" role="group" aria-label="How the changes are laid out">
      {option('unified', 'Unified')}
      {option('split', 'Split')}
    </div>
  )
}
