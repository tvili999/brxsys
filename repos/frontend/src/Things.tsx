import { Button, Pill } from '@brxsys/ui-kit'
import { MessageSquare, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'
import { Said } from './CommentView'
import type { Line } from './diff'
import type { Place } from './discussions'
import { excerpt } from './excerpt'
import { whereNow, type Thing } from './grouped'
import { rememberPlace, useKeptPlace } from './keepPlace'
import { FewLines } from './Lines'
import { watch } from './near'
import { inSentence } from './places'
import { SentNote } from './SentNote'
import { Thread } from './Thread'
import { useDesk, useDraft, useStatus } from './useDesk'
import { Writer } from './Writer'

/** Discussions and drafts under each other. */
export function Things({ things }: { things: Thing[] }) {
  return things.map((thing) => {
    const about = whereNow(thing)
    if (!thing.discussion) return <DraftView key={thing.id} thing={thing} name={about.name} />
    const lines = thing.spot.kind !== 'lines' && thing.discussion.outdated && thing.place?.lines ? <OldLines place={thing.place} /> : null
    const more = about.note && (
      <div className="thread-about">
        {about.note}
        {lines}
      </div>
    )
    return <Thread key={thing.id} discussion={thing.discussion} name={about.name} about={more} />
  })
}

/** The lines that an outdated comment was about, asked for once they're near the window. */
function OldLines({ place }: { place: Place }) {
  const { oldLines } = useDesk()
  const [lines, setLines] = useState<Line[] | null>(null)
  const element = useRef<HTMLDivElement>(null)
  useEffect(() => {
    let live = true
    const unwatch = watch(element.current!, (near) => {
      if (!near) return
      unwatch()
      void oldLines(place).then((found) => {
        if (!live) return
        rememberPlace()
        setLines(found)
      })
    })
    return () => {
      live = false
      unwatch()
    }
  }, [oldLines, place])
  useKeptPlace()
  return <div ref={element}>{lines && <FewLines lines={lines.slice(-8)} />}</div>
}

/** The draft of a new discussion: being written, waiting to be, or on its way. */
function DraftView({ thing, name }: { thing: Thing; name: string }) {
  const { talk, drafts, me, writing, write, sheet } = useDesk()
  const draft = useDraft(thing.id)
  const status = useStatus(draft)
  if (!draft) return null
  if (status) {
    const edit = () => {
      talk.reopen(draft.id)
      write(draft.id)
    }
    return (
      <section className="thread" id={`draft:${draft.id}`} tabIndex={-1} aria-label={`Your comment on ${name}`}>
        <div className="thread-head">
          <span className="thread-fold">
            <MessageSquare aria-hidden />
            <strong>{name}</strong>
          </span>
        </div>
        <div className="comment comment--sending">
          <Said author={me ?? ''} when="now" body={draft.body} />
          <SentNote draft={draft} status={status} onEdit={edit} />
        </div>
      </section>
    )
  }
  if (writing === draft.id) return sheet ? null : <NewWriter id={draft.id} name={name} />
  if (!draft.body.trim()) return null
  return (
    <div className="thread thread--folded" id={`draft:${draft.id}`} tabIndex={-1}>
      <button type="button" className="thread-fold" onClick={() => write(draft.id)}>
        <MessageSquare aria-hidden />
        <span className="thread-sum">
          {name}
          <span className="thread-people"> · {excerpt(draft.body)}</span>
        </span>
        <Pill tone="accent" className="small-pill">
          Draft
        </Pill>
      </button>
      <Button size="sm" variant="ghost" icon={<Trash2 />} aria-label="Discard the draft" title="Discard the draft" onClick={() => drafts.remove(draft.id)} />
    </div>
  )
}

const byTouch = () => !window.matchMedia('(hover: hover)').matches && !document.activeElement?.matches('.line-pick:focus-visible')

/** Writes a new discussion. After a tap the keyboard waits, as more lines can be picked first. */
export function NewWriter({ id, name }: { id: string; name: string }) {
  const { talk, drafts, write } = useDesk()
  const draft = useDraft(id)
  const [touched] = useState(byTouch)
  if (!draft) return null
  const close = () => {
    const row = document.querySelector<HTMLElement>('.line--picked .line-pick')
    write(null)
    // For the keyboard, to go on from there.
    row?.focus({ preventScroll: true })
  }
  return (
    <Writer
      draft={id}
      title={name}
      label={`Your comment on ${inSentence(name)}`}
      submit="Comment"
      autoFocus={!touched || !draft.place}
      onCancel={close}
      onSubmit={() => {
        // The answer to a discussion that's gone becomes one of its own.
        if (draft.kind !== 'start') drafts.put({ ...draft, kind: 'start', place: null, discussion: null, comment: null })
        close()
        void talk.send(id)
      }}
    />
  )
}
