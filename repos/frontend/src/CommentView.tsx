import { Avatar, Button, formatTimeAgo, IconButton, Modal } from '@brxsys/ui-kit'
import { Pencil, Trash2 } from '@brxsys/ui-kit/icons'
import { useState, type ReactNode } from 'react'
import type { Comment, Discussion } from './discussions'
import { Markdown } from './Markdown'
import { SentNote } from './SentNote'
import { focusThread, useDesk, useDraftOf, useStatus } from './useDesk'
import { Writer } from './Writer'

/** Who said something and when, and what. */
export function Said({ author, when, actions, body }: { author: string; when: ReactNode; actions?: ReactNode; body: string }) {
  const { base } = useDesk()
  return (
    <>
      <div className="comment-head">
        <Avatar name={author || '?'} size={24} shape="circle" aria-hidden />
        <strong className="comment-author">{author || 'Someone'}</strong>
        <span className="comment-when">{when}</span>
        {actions}
      </div>
      <div className="comment-body">
        <Markdown text={body} base={base} />
      </div>
    </>
  )
}

export function When({ at }: { at: string }) {
  const time = new Date(at)
  if (Number.isNaN(time.getTime())) return null
  return (
    <time dateTime={at} title={time.toLocaleString()}>
      {formatTimeAgo(time)}
    </time>
  )
}

/** A comment, with changing and deleting it when it's the user's own. */
export function CommentView({ discussion, comment }: { discussion: Discussion; comment: Comment }) {
  const { talk, drafts, mayComment } = useDesk()
  const edit = useDraftOf('edit', discussion.id, comment.id)
  const status = useStatus(edit)
  const [deleting, setDeleting] = useState(false)

  const change = () => {
    if (edit) return
    drafts.put({ id: crypto.randomUUID(), kind: 'edit', place: discussion.place, discussion: discussion.id, comment: comment.id, body: comment.body, was: comment.body, sent: null })
  }
  if (edit && !status) {
    // Someone may have changed the comment elsewhere meanwhile: that stays.
    const same = edit.body === comment.body || edit.body === edit.was
    return (
      <div className="comment">
        <Writer
          draft={edit.id}
          label="The comment’s text"
          submit="Save"
          autoFocus
          onSubmit={() => {
            if (same) drafts.remove(edit.id)
            else void talk.send(edit.id)
            focusThread(discussion.id)
          }}
          onCancel={(byKey) => {
            if (byKey && !same) return
            drafts.remove(edit.id)
            focusThread(discussion.id)
          }}
        />
      </div>
    )
  }
  return (
    <div className="comment">
      <Said
        author={comment.author}
        when={<When at={comment.created_at} />}
        body={edit?.body ?? comment.body}
        actions={
          comment.mine &&
          mayComment &&
          !edit && (
            <span className="comment-actions">
              <IconButton size="sm" variant="ghost" icon={<Pencil />} label="Change the comment" onClick={change} />
              <IconButton size="sm" variant="ghost" icon={<Trash2 />} label="Delete the comment" onClick={() => setDeleting(true)} />
            </span>
          )
        }
      />
      {edit && status && <SentNote draft={edit} status={status} onEdit={() => talk.reopen(edit.id)} />}
      <Modal
        open={deleting}
        onClose={() => setDeleting(false)}
        title="Delete this comment?"
        description="It can’t be brought back."
        icon={<Trash2 />}
        tone="rose"
        actions={
          <>
            <Button onClick={() => setDeleting(false)}>Cancel</Button>
            <Button
              variant="danger"
              onClick={() => {
                setDeleting(false)
                void talk.erase(discussion, comment)
                focusThread(discussion.id)
              }}
            >
              Delete
            </Button>
          </>
        }
      />
    </div>
  )
}
