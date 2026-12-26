import { Button, cx, Modal, useToast } from '@brxsys/ui-kit'
import { Check, Ellipsis, Pencil, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type Ref } from 'react'
import { api, type Comment, type Thread } from '../api'
import { shortDate } from '../history/list'
import { whoMade, type Made } from '../history/sessions'
import { SessionLink, WhoIcon } from '../history/Who'
import { Menu, MenuItem } from '../Menu'
import { session } from '../session'
import { readable } from './anchor'
import { dropSecondClick } from './secondClick'
import { commentDate, written } from './threads'

/** What the cards of a page's threads need, and do. */
export type ThreadTools = {
  titleOf: (made: Made) => string | undefined
  /** Shows a thread as a change left it. */
  put: (thread: Thread) => void
  /** Loads the threads again. */
  load: () => Promise<void>
  /** A thread was resolved. */
  onResolved: (thread: Thread) => void
}

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** The backend's `MAX_BODY`. */
const MAX_BODY = 10_000

type FormProps = {
  /** What the text is for: it's kept under this until it's sent. */
  name: string
  label: string
  placeholder: string
  /** What's there to change. */
  initial?: string
  submit: string
  autoFocus?: boolean
  onSubmit: (body: string) => Promise<void>
  /** Without it there's no "Cancel", and the button to send shows once something's typed. */
  onCancel?: () => void
}

/** Whether the focus is within an element, or nowhere, as when what had it went: then it can be moved. */
const hasFocus = (element: Element | null | undefined) => document.activeElement === document.body || !!element?.contains(document.activeElement)

/** A field for a comment. */
export function CommentForm({ name, label, placeholder, initial = '', submit, autoFocus = false, onSubmit, onCancel }: FormProps) {
  const toast = useToast()
  const [text, setText] = useState(() => written.get(name) ?? initial)
  const [sending, setSending] = useState(false)
  const busy = useRef(false)
  const field = useRef<HTMLTextAreaElement>(null)
  const body = text.trim()

  const change = (next: string) => {
    setText(next)
    if (next === initial) written.delete(name)
    else written.set(name, next)
  }

  useEffect(() => {
    if (!autoFocus) return
    // After a dialog around it has opened, which takes the focus.
    const timer = window.setTimeout(() => {
      const { current } = field
      current?.focus({ preventScroll: true })
      current?.setSelectionRange(current.value.length, current.value.length)
    })
    return () => window.clearTimeout(timer)
  }, [autoFocus])

  useLayoutEffect(() => {
    const { current } = field
    if (!current) return
    current.style.height = '0'
    current.style.height = `${current.scrollHeight}px`
  }, [text])

  const send = async () => {
    if (!body || busy.current) return
    busy.current = true
    const { current } = field
    const byButton = document.activeElement !== current
    setSending(true)
    try {
      await onSubmit(body)
      written.delete(name)
      setText('')
      // The button goes with the text. A form that can be cancelled goes itself.
      if (byButton && !onCancel && hasFocus(current?.form)) current?.focus({ preventScroll: true })
    } catch (err) {
      toast({ tone: 'rose', message: `The comment wasn't saved: ${messageOf(err)}` })
    } finally {
      busy.current = false
      setSending(false)
    }
  }
  const cancel = () => {
    written.delete(name)
    onCancel?.()
  }

  return (
    <form
      className="wk-comment-form"
      onSubmit={(event) => {
        event.preventDefault()
        void send()
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || event.nativeEvent.isComposing || !onCancel) return
        event.preventDefault()
        event.stopPropagation()
        // Unlike with "Cancel", what's typed is kept for the next time.
        if (!busy.current) onCancel()
      }}
    >
      <textarea
        ref={field}
        rows={1}
        value={text}
        maxLength={MAX_BODY}
        placeholder={placeholder}
        aria-label={label}
        readOnly={sending}
        onChange={(event) => change(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return
          if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
            event.preventDefault()
            void send()
          }
        }}
      />
      {(onCancel || body) && (
        <div className="wk-comment-actions">
          {onCancel && (
            <Button size="sm" variant="ghost" onClick={cancel}>
              Cancel
            </Button>
          )}
          <Button size="sm" variant="primary" type="submit" disabled={!body} loading={sending}>
            {submit}
          </Button>
        </div>
      )}
    </form>
  )
}

function CommentItem({ comment, last, active, tools }: { comment: Comment; last: boolean; active: boolean; tools: ThreadTools }) {
  const toast = useToast()
  const [editing, setEditing] = useState(() => written.has(`edit:${comment.id}`))
  const [deleting, setDeleting] = useState(false)
  const item = useRef<HTMLLIElement>(null)
  const state = session.getState()
  const mine = state.status === 'ready' && state.grant.user.id === comment.user_id
  const who = whoMade(comment.username, comment)

  const endEdit = () => {
    if (hasFocus(item.current)) item.current?.closest<HTMLElement>('.wk-thread')?.focus({ preventScroll: true })
    setEditing(false)
  }

  const remove = async () => {
    setDeleting(false)
    try {
      await api.deleteComment(comment.id)
    } catch (err) {
      toast({ tone: 'rose', message: messageOf(err) })
    }
    await tools.load()
  }

  return (
    <li ref={item} className="wk-comment">
      <div className="wk-comment-header">
        <WhoIcon username={comment.username} made={comment} />
        <span className="wk-comment-who">{who}</span>
        <time dateTime={comment.created_at} title={new Date(comment.created_at).toLocaleString()}>
          {commentDate(comment.created_at, shortDate)}
        </time>
        {active && mine && !editing && (
          <Menu label={`Actions for the comment by ${who}`} button={<Ellipsis aria-hidden />} buttonClassName="wk-menu-button">
            {(close) => (
              <>
                {/* What the agent wrote stays its words. */}
                {comment.package === null && (
                  <MenuItem lead={<Pencil aria-hidden />} onClick={() => (close(), setEditing(true))}>
                    Edit
                  </MenuItem>
                )}
                <MenuItem className="menu-item--danger" lead={<Trash2 aria-hidden />} onClick={() => (close(), setDeleting(true))}>
                  Delete
                </MenuItem>
              </>
            )}
          </Menu>
        )}
      </div>
      <SessionLink made={comment} title={tools.titleOf(comment)} />
      {editing && active ? (
        <CommentForm
          name={`edit:${comment.id}`}
          label="Comment"
          placeholder="Comment"
          initial={comment.body}
          submit="Save"
          autoFocus
          onSubmit={async (body) => {
            tools.put(await api.editComment(comment.id, body))
            endEdit()
          }}
          onCancel={endEdit}
        />
      ) : (
        <p className="wk-comment-body">
          {comment.body}
          {comment.edited_at && (
            <small title={new Date(comment.edited_at).toLocaleString()}> (edited)</small>
          )}
        </p>
      )}
      <Modal
        open={deleting}
        onClose={() => setDeleting(false)}
        icon={<Trash2 />}
        tone="rose"
        title="Delete this comment?"
        description={last ? 'It’s the only one on this text. It can’t be brought back.' : 'It can’t be brought back.'}
        actions={
          <>
            <Button variant="ghost" onClick={(event) => (dropSecondClick(event), setDeleting(false))}>
              Keep it
            </Button>
            <Button variant="danger" onClick={(event) => (dropSecondClick(event), void remove())}>
              Delete comment
            </Button>
          </>
        }
      />
    </li>
  )
}

/** The text a thread is about, where the text itself isn't beside it. */
export const Quote = ({ children }: { children: string }) => <blockquote className="wk-quote">{readable(children)}</blockquote>

type CardProps = {
  thread: Thread
  active: boolean
  tools: ThreadTools
  /** The text it's about, when that's to be shown. */
  quote?: string
  /** What's below the comments, instead of the reply and "Resolve". */
  actions?: ReactNode
  onActivate?: () => void
  ref?: Ref<HTMLElement>
}

/** How many comments an inactive thread shows in full before it leaves out those in the middle. */
const SHORT = 3

/** A thread: its comments, and while it's the active one a reply and "Resolve". */
export function ThreadCard({ thread, active, tools, quote, actions, onActivate, ref }: CardProps) {
  const toast = useToast()
  const { comments } = thread
  const hidden = active || actions || comments.length <= SHORT ? 0 : comments.length - 2
  const shown = hidden ? [comments[0], comments.at(-1)!] : comments

  const resolve = async () => {
    try {
      tools.onResolved(await api.resolve(thread.id))
    } catch (err) {
      toast({ tone: 'rose', message: messageOf(err) })
      await tools.load()
    }
  }

  return (
    <section
      ref={ref}
      className={cx('wk-thread', active && 'wk-thread--active')}
      aria-label={`Comments on “${readable(quote ?? thread.quote)}”`}
      aria-current={(onActivate && active) || undefined}
      tabIndex={onActivate ? 0 : -1}
      onFocus={onActivate}
      onClick={onActivate}
    >
      {quote !== undefined && <Quote>{quote}</Quote>}
      <ol>
        {shown.map((comment, index) => [
          index === 1 && hidden > 0 && (
            <li key="more" className="wk-comment-more">
              {hidden} more {hidden === 1 ? 'comment' : 'comments'}
            </li>
          ),
          <CommentItem key={comment.id} comment={comment} last={comments.length === 1} active={active} tools={tools} />,
        ])}
      </ol>
      {actions}
      {active && !actions && (
        <>
          <CommentForm
            name={`reply:${thread.id}`}
            label="Reply"
            placeholder="Reply"
            submit="Reply"
            onSubmit={async (body) => tools.put(await api.reply(thread.id, body))}
          />
          <button type="button" className="wk-resolve" onClick={() => void resolve()}>
            <Check aria-hidden />
            Resolve
          </button>
        </>
      )}
    </section>
  )
}
