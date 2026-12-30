import { cx, formatTimeAgo, Pill } from '@brxsys/ui-kit'
import { ArrowRight, GitMerge, GitPullRequest, GitPullRequestClosed, GitPullRequestDraft, MessageSquare } from '@brxsys/ui-kit/icons'
import { memo } from 'react'
import type { ReviewState } from './contract'
import { PlaceLink } from './PlaceLink'
import type { ListedReview } from './reviews'
import { TaskLinks } from './TaskLinks'
import type { Task } from './tasks'

const STATES = {
  open: { Icon: GitPullRequest, label: 'Open' },
  draft: { Icon: GitPullRequestDraft, label: 'Draft' },
  merged: { Icon: GitMerge, label: 'Merged' },
  closed: { Icon: GitPullRequestClosed, label: 'Closed' },
} satisfies Record<ReviewState, unknown>

type ReviewRowProps = { review: ListedReview; project: string; tasks: Task[] | undefined; onOpen: (address: string) => void }

export const ReviewRow = memo(function ReviewRow({ review, project, tasks, onOpen }: ReviewRowProps) {
  const { url, title, number, state, author, source_branch, target_branch, updatedAt, comments } = review
  const { Icon, label } = STATES[state]
  return (
    <li className="review" data-address={url}>
      <span className={cx('review-state', `review-state--${state}`)} title={label}>
        <Icon aria-label={label} />
      </span>
      <div className="review-text">
        <div className="review-head">
          <PlaceLink className="review-title" to={{ kind: 'review', address: url, commit: null, project }} title={title} onOpen={() => onOpen(url)}>
            {title}
          </PlaceLink>
          {state === 'draft' && <Pill className="small-pill review-draft">Draft</Pill>}
        </div>
        <div className="review-about">
          <span className="review-number">{number}</span>
          <span className="review-branches">
            <code title={source_branch}>{source_branch}</code>
            <ArrowRight aria-label="to" />
            <code title={target_branch}>{target_branch}</code>
          </span>
          <span className="review-author">{author}</span>
          {updatedAt && (
            <time dateTime={updatedAt} title={new Date(updatedAt).toLocaleString()}>
              {formatTimeAgo(updatedAt)}
            </time>
          )}
          <Comments count={comments} className="review-comments--beside" />
        </div>
      </div>
      <Comments count={comments} className="review-comments--apart" />
      <TaskLinks tasks={tasks} />
    </li>
  )
})

function Comments({ count, className }: { count: number | null; className: string }) {
  if (!count) return null
  return (
    <span className={cx('review-comments', className)} title={`${count} ${count === 1 ? 'comment' : 'comments'}`}>
      <MessageSquare aria-hidden />
      {count}
      <span className="bx-visually-hidden"> {count === 1 ? 'comment' : 'comments'}</span>
    </span>
  )
}
