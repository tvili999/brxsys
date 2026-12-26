import { Button, IconButton, Modal } from '@brxsys/ui-kit'
import { MessageSquareText, RotateCcw, X } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useRef, type ReactNode } from 'react'
import type { Thread } from '../api'
import type { ThreadKey } from '../editor/comments'
import { shortDate } from '../history/list'
import { whoMade } from '../history/sessions'
import { dropSecondClick } from './secondClick'
import { stack, type Places } from './stack'
import { CommentForm, Quote, ThreadCard, type ThreadTools } from './ThreadCard'
import { commentDate } from './threads'

type Shared = {
  threads: Thread[]
  active: ThreadKey | null
  tools: ThreadTools
  onActivate: (thread: ThreadKey | null) => void
}

type New = {
  page: number
  /** The text it's about. */
  quote: string
  onSubmit: (body: string) => Promise<void>
  onCancel: () => void
}

const NewForm = ({ page, onSubmit, onCancel }: New) => (
  <CommentForm name={`new:${page}`} label="New comment" placeholder="Comment" submit="Comment" autoFocus onSubmit={onSubmit} onCancel={onCancel} />
)

/** The threads beside the page, each at its text. */
export function CommentColumn({ threads, places, active, tools, onActivate, starting }: Shared & { places: Places; starting: New | null }) {
  const cards = useRef(new Map<ThreadKey, HTMLElement>())
  const keep = (key: ThreadKey) => (element: HTMLElement | null) => {
    if (element) cards.current.set(key, element)
    else cards.current.delete(key)
  }

  const beside: { key: ThreadKey; from: number; top: number; card: ReactNode }[] = []
  const add = (key: ThreadKey, card: ReactNode) => {
    const place = places.get(key)
    if (place) beside.push({ key, ...place, card })
  }
  for (const thread of threads) {
    add(
      thread.id,
      <ThreadCard key={thread.id} ref={keep(thread.id)} thread={thread} active={active === thread.id} tools={tools} onActivate={() => onActivate(thread.id)} />,
    )
  }
  if (starting) {
    add(
      'new',
      <section key="new" ref={keep('new')} className="wk-thread wk-thread--active" aria-label="New comment" onFocus={() => onActivate('new')}>
        <NewForm {...starting} />
      </section>,
    )
  }
  beside.sort((a, b) => a.top - b.top || a.from - b.from)

  // With every render, and when a card changes its height by itself.
  useLayoutEffect(() => {
    const place = () => {
      const elements = beside.map(({ key }) => cards.current.get(key)!)
      const tops = stack(
        // The first line of a comment is beside its text's.
        beside.map(({ top }, index) => ({ top: top - 14, height: elements[index].offsetHeight })),
        beside.findIndex(({ key }) => key === active),
      )
      elements.forEach((element, index) => (element.style.top = `${tops[index]}px`))
    }
    place()
    const observer = new ResizeObserver(place)
    for (const element of cards.current.values()) observer.observe(element)
    return () => observer.disconnect()
  })

  // A thread that was just started takes the focus from its form, once it's at its text.
  const started = useRef(false)
  useLayoutEffect(() => {
    if (starting) started.current = true
    else if (started.current) {
      const card = active === null ? undefined : cards.current.get(active)
      if (active !== null && !card) return
      started.current = false
      if (document.activeElement === document.body) card?.focus({ preventScroll: true })
    }
  })

  return (
    <aside className="wk-threads" aria-label="Comments">
      {beside.map(({ card }) => card)}
    </aside>
  )
}

/** On narrow frames: the active thread, or the one being started, over the page. */
export function CommentSheet({ threads, active, tools, onActivate, starting }: Shared & { starting: New | null }) {
  const thread = starting ? undefined : threads.find(({ id }) => id === active)
  const close = () => (starting ? starting.onCancel() : onActivate(null))
  return (
    <Modal
      open={starting !== null || thread !== undefined}
      onClose={close}
      className="wk-sheet"
      title={
        <span className="wk-sheet-title">
          {starting ? 'New comment' : 'Comments'}
          <IconButton size="sm" variant="ghost" label="Close" icon={<X />} onClick={(event) => (dropSecondClick(event), close())} />
        </span>
      }
    >
      {starting && (
        <section aria-label="New comment">
          <Quote>{starting.quote}</Quote>
          <NewForm {...starting} />
        </section>
      )}
      {thread && <ThreadCard key={thread.id} thread={thread} active quote={thread.quote} tools={tools} />}
    </Modal>
  )
}

/** The threads whose text isn't in the page any more, below it. */
export function LostThreads({ threads, active, tools, onActivate }: Shared) {
  if (!threads.length) return null
  return (
    <section className="wk-lost">
      <h2>Comments on text that’s gone</h2>
      {threads.map((thread) => (
        <ThreadCard
          key={thread.id}
          thread={thread}
          active={active === thread.id}
          quote={thread.original_quote}
          tools={tools}
          onActivate={() => onActivate(thread.id)}
        />
      ))}
    </section>
  )
}

type ResolvedProps = {
  open: boolean
  onClose: () => void
  threads: Thread[]
  tools: ThreadTools
  onReopen: (thread: Thread) => void
}

/** The resolved threads, from the page's menu. */
export function ResolvedThreads({ open, onClose, threads, tools, onReopen }: ResolvedProps) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      className="wk-sheet"
      icon={<MessageSquareText />}
      title="Resolved comments"
      actions={
        <Button variant="ghost" onClick={(event) => (dropSecondClick(event), onClose())}>
          Close
        </Button>
      }
    >
      {open &&
        threads.map((thread) => (
          <ThreadCard
            key={thread.id}
            thread={thread}
            active={false}
            quote={thread.original_quote}
            tools={tools}
            actions={
              <div className="wk-resolved">
                <span>
                  Resolved by {whoMade(thread.resolved_by ?? '', { package: thread.resolved_package, session_id: thread.resolved_session })},{' '}
                  <time dateTime={thread.resolved_at!}>{commentDate(thread.resolved_at!, shortDate)}</time>
                </span>
                <Button size="sm" icon={<RotateCcw />} onClick={(event) => (dropSecondClick(event), onReopen(thread))}>
                  Reopen
                </Button>
              </div>
            }
          />
        ))}
    </Modal>
  )
}
