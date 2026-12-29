import { CommentItem, NewComment } from './Comments'
import { HistoryItem } from './History'
import { Section } from './parts'
import { FILTERS, timeline, type Filter } from './timeline'
import { useComments } from './useComments'
import type { LoadedTask } from './useTask'

type Props = {
  page: LoadedTask
  me: string | null
  filter: Filter
  setFilter: (filter: Filter) => void
}

/** Comments and history in one timeline, and the box for a new comment. */
export function Activity({ page, me, filter, setFilter }: Props) {
  const comments = useComments(page)
  const count = page.task.comments.length
  const items = timeline(page.task.comments, page.events, filter)
  return (
    <Section
      className="task-section--activity"
      title="Activity"
      count={`${count} ${count === 1 ? 'comment' : 'comments'}`}
      actions={
        <div className="segmented" role="tablist" aria-label="Show">
          {FILTERS.map((f) => (
            <button key={f} type="button" role="tab" aria-selected={filter === f} onClick={() => setFilter(f)}>
              {f}
            </button>
          ))}
        </div>
      }
    >
      {items.length ? (
        <ol className="timeline">
          {items.map((item) =>
            item.kind === 'comment' ? (
              <CommentItem key={item.key} comment={item.comment} page={page} comments={comments} mine={item.comment.author === me} />
            ) : (
              <HistoryItem key={item.key} event={item.event} />
            ),
          )}
        </ol>
      ) : (
        <p className="muted">Nothing here yet.</p>
      )}
      <NewComment page={page} comments={comments} />
    </Section>
  )
}
