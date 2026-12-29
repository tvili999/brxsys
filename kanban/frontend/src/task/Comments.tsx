import { Avatar, Button, formatTimeAgo, IconButton } from '@brxsys/ui-kit'
import { Pencil, Trash2 } from '@brxsys/ui-kit/icons'
import type { Comment } from '../api'
import { Markdown } from '../Markdown'
import { MarkdownEditor } from '../MarkdownEditor'
import { orderComments, type CommentOrder } from './timeline'
import type { Comments } from './useComments'
import type { LoadedTask } from './useTask'

type Props = { page: LoadedTask; comments: Comments }

/** The conversation, with the box for a new comment at its newest end. */
export function CommentList({ page, comments, me, order }: Props & { me: string | null; order: CommentOrder }) {
  const items = orderComments(page.task.comments, order)
  const list = items.length ? (
    <ol key="list" className="timeline">
      {items.map((comment) => (
        <CommentItem key={comment.id} comment={comment} page={page} comments={comments} mine={comment.author === me} />
      ))}
    </ol>
  ) : (
    <p key="list" className="muted">
      No comments yet.
    </p>
  )
  // Keyed, so switching the order moves the box with what's in it rather than making a new one.
  const box = <NewComment key="new" page={page} comments={comments} />
  return <>{order === 'newest' ? [box, list] : [list, box]}</>
}

/** A comment, or its editor. Its author can change and delete it. */
function CommentItem({ comment, page, comments, mine }: Props & { comment: Comment; mine: boolean }) {
  const { editing, setEditing, saveEdit, remove } = comments
  const draft = editing?.id === comment.id ? editing.body : null
  return (
    <li className="comment">
      <Avatar name={comment.author} size={30} />
      <div className="comment-bubble">
        <div className="comment-head">
          <strong>{comment.author}</strong>
          <time dateTime={comment.created_at}>{formatTimeAgo(comment.created_at)}</time>
          {comment.updated_at !== comment.created_at && <span>edited</span>}
          {mine && draft === null && (
            <span className="comment-actions">
              <IconButton size="sm" variant="ghost" label="Edit comment" icon={<Pencil />} onClick={() => setEditing({ id: comment.id, body: comment.body })} />
              <IconButton size="sm" variant="ghost" label="Delete comment" icon={<Trash2 />} onClick={() => remove(comment.id)} />
            </span>
          )}
        </div>
        {draft !== null ? (
          <MarkdownEditor
            compact
            focused
            label="Edit comment"
            taskId={page.task.id}
            value={draft}
            onChange={(body) => setEditing({ id: comment.id, body })}
            rows={3}
            autoFocus
            onError={page.fail}
            onSubmit={() => void saveEdit()}
            actions={
              <>
                <Button size="sm" variant="ghost" onClick={() => setEditing(null)}>
                  Cancel
                </Button>
                <Button size="sm" variant="primary" disabled={!draft.trim()} onClick={() => void saveEdit()}>
                  Save
                </Button>
              </>
            }
          />
        ) : (
          <Markdown text={comment.body} files={page.task.attachments} />
        )}
      </div>
    </li>
  )
}

/** The box for a new comment. */
function NewComment({ page, comments: { draft, setDraft, send } }: Props) {
  return (
    <MarkdownEditor
      compact
      label="New comment"
      taskId={page.task.id}
      value={draft}
      onChange={setDraft}
      rows={2}
      placeholder="Write a comment…"
      onError={page.fail}
      onSubmit={() => void send()}
      actions={
        <Button size="sm" variant="primary" disabled={!draft.trim()} onClick={() => void send()}>
          Comment
        </Button>
      }
    />
  )
}
