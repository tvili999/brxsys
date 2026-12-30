import { cx } from '@brxsys/ui-kit'
import { GitBranch, Tag } from '@brxsys/ui-kit/icons'
import { memo, useMemo, type CSSProperties, type ReactNode } from 'react'
import { shortId, writtenOn } from './commits'
import type { Ref } from './history'
import type { Row } from './lanes'
import { splitMessage } from './message'
import { PlaceLink } from './PlaceLink'
import type { ListedReview } from './reviews'

export type Reviews = ReadonlyMap<string, ListedReview>

type GraphRowProps = {
  row: Row
  top: number
  number: number
  project: string
  reviews: Reviews
  chips: number
  isActive: boolean
  isOpened: boolean
  mark: 'found' | 'current' | null
  onToggle: (id: string) => void
  children?: ReactNode
}

export const GraphRow = memo(function GraphRow({ row, top, number, project, reviews, chips, isActive, isOpened, mark, onToggle, children }: GraphRowProps) {
  const { commit, refs, color } = row
  const title = useMemo(() => splitMessage(commit.message).title ?? 'No commit message', [commit])
  return (
    <li
      className={cx('graph-row', isOpened && 'graph-row--opened', mark && 'graph-row--found', mark === 'current' && 'graph-row--current', commit.parents.length > 1 && 'graph-row--merge')}
      data-commit={commit.id}
      style={{ '--top': `${top}px` } as CSSProperties}
      aria-posinset={number}
      aria-setsize={-1}
    >
      <div className="graph-line">
        <span className={cx('graph-chips', `graph-color--${color}`)}>
          {refs.slice(0, chips).map((ref) => (
            <Chip key={`${ref.kind} ${ref.name}`} of={ref} reviews={reviews} project={project} />
          ))}
          {refs.length > chips && (
            <span className="graph-chip graph-chip--more" title={refs.slice(chips).map(({ name }) => name).join('\n')}>
              +{refs.length - chips}
            </span>
          )}
        </span>
        <button type="button" className="graph-title" tabIndex={isActive ? 0 : -1} aria-expanded={isOpened} title={title} onClick={() => onToggle(commit.id)}>
          {title}
        </button>
        <span className="graph-author">{commit.author || 'Someone'}</span>
        <time className="graph-date" dateTime={commit.created_at}>
          {writtenOn(commit.created_at)}
        </time>
        <code className="graph-hash">{shortId(commit.id)}</code>
      </div>
      {children}
    </li>
  )
})

export function Chip({ of: { kind, name }, reviews, project }: { of: Ref; reviews: Reviews; project: string }) {
  const review = kind === 'branch' ? reviews.get(name) : undefined
  const Icon = kind === 'tag' ? Tag : GitBranch
  const inside = (
    <>
      <Icon aria-label={kind === 'tag' ? 'Tag' : 'Branch'} />
      <span className="graph-chip-name">{name}</span>
      {review && <strong>{review.number}</strong>}
    </>
  )
  if (!review) {
    return (
      <span className="graph-chip" title={name}>
        {inside}
      </span>
    )
  }
  return (
    <PlaceLink className="graph-chip graph-chip--review" title={`${name}\n${review.title}`} to={{ kind: 'review', address: review.url, commit: null, project }}>
      {inside}
    </PlaceLink>
  )
}
