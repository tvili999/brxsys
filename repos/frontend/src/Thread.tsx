import { Button, Pill } from '@brxsys/ui-kit'
import { Check, ChevronDown, MessageSquare, RotateCcw, TriangleAlert } from '@brxsys/ui-kit/icons'
import { memo, useState, useSyncExternalStore, type ReactNode } from 'react'
import { CommentView, Said } from './CommentView'
import type { Discussion } from './discussions'
import { excerpt } from './excerpt'
import { countComments } from './grouped'
import { inSentence } from './places'
import { Connect, SentNote } from './SentNote'
import { focusThread, useDesk, useDraftOf, useStatus } from './useDesk'
import { Writer } from './Writer'

export function StatePill({ discussion }: { discussion: Discussion }) {
  if (!discussion.resolvable) return null
  return (
    <Pill tone={discussion.resolved ? 'green' : 'peach'} className="small-pill">
      {discussion.resolved ? 'Resolved' : 'Open'}
    </Pill>
  )
}

/** A discussion. `name` says what it's about, and `about` more of it, such as lines that are gone. */
export const Thread = memo(function Thread({ discussion, name, about }: { discussion: Discussion; name: string; about?: ReactNode }) {
  const { talk, isFolded, fold, mayComment, mayResolve } = useDesk()
  const { id, comments, resolvable, resolved } = discussion
  const problem = useSyncExternalStore(talk.subscribe, () => talk.snapshot().problems.get(id))
  const folded = isFolded(discussion)
  const people = [...new Set(comments.map(({ author }) => author))].join(', ')
  const resolve = async () => {
    fold(id, !resolved)
    focusThread(id)
    // Then the reason is in it.
    if (!(await talk.resolve(discussion, !resolved))) fold(id, false)
  }
  return (
    <section className={folded ? 'thread thread--folded' : 'thread'} id={`thread:${id}`} tabIndex={-1} aria-label={`Discussion on ${inSentence(name)}`}>
      <div className="thread-head">
        <button type="button" className="thread-fold" aria-expanded={!folded} onClick={() => fold(id, !folded)}>
          <MessageSquare aria-hidden />
          {folded ? (
            <span className="thread-sum">
              {countComments(comments.length)} on {inSentence(name)}
              <span className="thread-people"> · {people}</span>
            </span>
          ) : (
            <strong>{name}</strong>
          )}
          <StatePill discussion={discussion} />
          {!folded && <ChevronDown aria-hidden className="thread-chevron" />}
        </button>
        {!folded && resolvable && mayResolve && (
          <Button size="sm" variant="ghost" icon={resolved ? <RotateCcw /> : <Check />} onClick={() => void resolve()}>
            {resolved ? 'Reopen' : 'Resolve'}
          </Button>
        )}
      </div>
      {!folded && (
        <>
          {about}
          {comments.map((comment) => (
            <CommentView key={comment.id} discussion={discussion} comment={comment} />
          ))}
          {problem && (
            <div className="sent-note sent-note--failed" role="alert">
              <TriangleAlert aria-hidden />
              <span className="sent-note-said">{problem.said}</span>
              <Connect page={problem.connect} />
            </div>
          )}
          {mayComment && <Reply discussion={discussion} />}
        </>
      )}
    </section>
  )
})

/** The answer that's being written or sent, or where to start one. */
function Reply({ discussion }: { discussion: Discussion }) {
  const { talk, drafts, me } = useDesk()
  const reply = useDraftOf('reply', discussion.id)
  const status = useStatus(reply)
  const [open, setOpen] = useState(false)
  if (reply && status) {
    const edit = () => {
      talk.reopen(reply.id)
      setOpen(true)
    }
    return (
      <div className="comment comment--sending">
        <Said author={me ?? ''} when="now" body={reply.body} />
        <SentNote draft={reply} status={status} onEdit={edit} />
      </div>
    )
  }
  if (reply && open) {
    const close = () => {
      setOpen(false)
      if (!reply.body.trim()) drafts.remove(reply.id)
      focusThread(discussion.id)
    }
    return (
      <Writer
        draft={reply.id}
        label="Your reply"
        submit="Reply"
        autoFocus
        onCancel={close}
        onSubmit={() => {
          setOpen(false)
          void talk.send(reply.id)
          focusThread(discussion.id)
        }}
      />
    )
  }
  const start = () => {
    if (!reply) drafts.put({ id: crypto.randomUUID(), kind: 'reply', place: discussion.place, discussion: discussion.id, comment: null, body: '', sent: null })
    setOpen(true)
  }
  return (
    <button type="button" className="reply" onClick={start}>
      <span className="reply-text">{reply?.body.trim() ? excerpt(reply.body) : 'Reply…'}</span>
      {reply?.body.trim() && (
        <Pill tone="accent" className="small-pill">
          Draft
        </Pill>
      )}
    </button>
  )
}
