import { cx, Pill, type Tone } from '@brxsys/ui-kit'
import { ChevronDown, ChevronRight } from '@brxsys/ui-kit/icons'
import { memo, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type Ref } from 'react'
import type { VoiceTiming } from '../api'
import { clock, type Entry } from './log'
import { useFollow } from './useFollow'

const TONES: Record<Entry['kind'], Tone> = {
  phrase: 'blue',
  ignored: 'neutral',
  turn: 'neutral',
  reply: 'accent',
  spoken: 'accent',
  pause: 'neutral',
  draft: 'accent',
  action: 'green',
  news: 'blue',
  edit: 'green',
  send: 'green',
}

export type EventListHandle = {
  /** Scrolls to an entry, if it isn't in sight. */
  show: (id: string) => void
  resume: () => void
}

/** The entries as a list, the newest at the bottom. The arrow keys go from one to the next. */
export function EventList({
  entries,
  texts,
  start,
  selected,
  onSelect,
  onFollowing,
  ref,
}: {
  entries: readonly Entry[]
  /** What the calls that run wrote so far, by entry. */
  texts: ReadonlyMap<string, string>
  start: number
  selected: string | null
  onSelect: (id: string) => void
  onFollowing: (following: boolean) => void
  ref: Ref<EventListHandle>
}) {
  const list = useRef<HTMLOListElement>(null)
  const { box, following, stick, onScroll, resume } = useFollow('y')
  useEffect(() => onFollowing(following), [onFollowing, following])
  useLayoutEffect(stick, [stick, entries])
  useEffect(() => {
    // Also when an entry's interim texts open.
    const observer = new ResizeObserver(stick)
    observer.observe(box.current!)
    observer.observe(list.current!)
    return () => observer.disconnect()
  }, [box, stick])
  useImperativeHandle(
    ref,
    () => ({
      show: (id) => list.current?.querySelector(`[data-entry="${CSS.escape(id)}"]`)?.scrollIntoView({ block: 'nearest' }),
      resume,
    }),
    [resume],
  )

  // Room for the longest time, so that what's after them lines up.
  const digits = clock((entries.at(-1)?.at ?? start) - start, true).length

  // One stop for Tab: the selected entry, or the newest.
  const stop = entries.some(({ id }) => id === selected) ? selected : entries.at(-1)?.id
  const onKeyDown = (event: KeyboardEvent) => {
    const step = { ArrowUp: -1, ArrowDown: 1, Home: -Infinity, End: Infinity }[event.key]
    const from = (event.target as Element).closest('[data-entry]')
    if (step === undefined || !from || !list.current) return
    event.preventDefault()
    const rows = [...list.current.querySelectorAll('[data-entry]')]
    const to = Math.min(rows.length - 1, Math.max(0, rows.indexOf(from) + step))
    rows[to].querySelector<HTMLElement>('.voice-event')?.focus()
  }

  return (
    <div ref={box} className="voice-events" onScroll={onScroll} onKeyDown={onKeyDown}>
      <ol ref={list} aria-label="Events" style={{ '--digits': digits } as CSSProperties}>
        {entries.map(({ id, kind, label, at, status, timing, text, interims, leftOut }) => (
          <Row
            key={id}
            id={id}
            tone={status === 'failed' ? 'rose' : status === 'cancelled' ? 'neutral' : TONES[kind]}
            label={label}
            time={at - start}
            status={status}
            timing={timing}
            text={texts.get(id) ?? text}
            interims={interims}
            leftOut={leftOut ?? 0}
            selected={id === selected}
            stop={id === stop}
            onSelect={onSelect}
          />
        ))}
      </ol>
    </div>
  )
}

const Row = memo(function Row({
  id,
  tone,
  label,
  time,
  status,
  timing,
  text,
  interims,
  leftOut,
  selected,
  stop,
  onSelect,
}: {
  id: string
  tone: Tone
  label: string
  /** Since the conversation's start. */
  time: number
  status: Entry['status']
  timing: string
  text: string
  interims: VoiceTiming['interims'] | undefined
  leftOut: number
  selected: boolean
  stop: boolean
  onSelect: (id: string) => void
}) {
  const [open, setOpen] = useState(false)
  const count = (interims?.length ?? 0) + leftOut
  const over = status === 'cancelled' || status === 'failed'
  return (
    <li data-entry={id} className={cx('voice-entry', selected && 'voice-entry--selected', over && `voice-entry--${status}`)}>
      <button
        type="button"
        className="voice-event"
        tabIndex={stop ? 0 : -1}
        aria-pressed={selected}
        onClick={() => onSelect(id)}
      >
        <time>{clock(time, true)}</time>
        <span className="voice-event-kind">
          <Pill tone={tone}>{label}</Pill>
        </span>
        <span className="voice-event-timing" title={timing}>
          {timing}
        </span>
        <span className={cx('voice-event-text', status === 'running' && 'voice-event-text--running')} dir="auto">
          {text}
        </span>
      </button>
      {count > 0 && (
        <button
          type="button"
          className="voice-interims-toggle"
          tabIndex={stop ? 0 : -1}
          aria-expanded={open}
          aria-label={`Interim results of ${label}: ${count}`}
          title="Interim results"
          onClick={() => setOpen(!open)}
        >
          {open ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
          {count}
        </button>
      )}
      {open && interims && (
        <ol className="voice-interims" aria-label={`Interim results of ${label}`}>
          {interims.map(({ before, text }, index) => (
            <li key={index}>
              <time>{clock(time - before, true)}</time>
              <span dir="auto">{text}</span>
            </li>
          ))}
          {leftOut > 0 && <li className="voice-interims-left">{leftOut} more between them weren’t kept.</li>}
        </ol>
      )}
    </li>
  )
})
