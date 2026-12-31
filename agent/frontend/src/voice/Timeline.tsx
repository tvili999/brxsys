import { cx } from '@brxsys/ui-kit'
import { memo, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useState, type ReactNode, type Ref } from 'react'
import { axisOf, clock, endOf, LANES, marksOf, roughly, xOf, type Bar, type Entry, type Lane } from './log'
import { useFollow } from './useFollow'

const LANE_NAMES: Record<Lane, string> = {
  voice: 'Voice',
  text: 'Text',
  reply: 'Reply',
  spoken: 'Spoken',
  draft: 'Draft',
  actions: 'Actions',
}

/** How far outside of what's shown bars are drawn, in px: they're there when it's scrolled. */
const MARGIN = 400
/** An action takes little time or none: how wide it's drawn at least, when the next one leaves it the
 * room. */
const ACTION_PX = 56
const MIN_BAR_PX = 5
/** A narrower bar has no room for its name. */
const MIN_LABEL_PX = 34

export type TimelineHandle = {
  /** Scrolls to an entry's bars, if they aren't in sight. */
  show: (entry: Entry) => void
  resume: () => void
}

/** The time now, each frame while `running`. */
function useClock(running: boolean, skew: number) {
  const [now, setNow] = useState(() => Date.now() + skew)
  useEffect(() => {
    if (!running) return
    let frame = 0
    const tick = () => {
      setNow(Date.now() + skew)
      frame = requestAnimationFrame(tick)
    }
    tick()
    return () => cancelAnimationFrame(frame)
  }, [running, skew])
  return now
}

/** The entries' bars on one time axis, a lane for each kind. Only those in sight are drawn. */
export function Timeline({
  entries,
  names,
  start,
  skew,
  selected,
  onSelect,
  onFollowing,
  ref,
}: {
  entries: readonly Entry[]
  /** What's written on the bars of the calls, by entry. */
  names: ReadonlyMap<string, string>
  start: number
  skew: number
  selected: string | null
  onSelect: (id: string) => void
  onFollowing: (following: boolean) => void
  ref: Ref<TimelineHandle>
}) {
  const bars = useMemo(() => entries.flatMap(({ bars }) => bars), [entries])
  const now = useClock(bars.some(({ to }) => to === null), skew)
  const axis = useMemo(() => axisOf(bars, now), [bars, now])

  const [view, setView] = useState({ left: 0, width: 0 })
  const { box: scroller, following, stick, onScroll, resume } = useFollow('x')
  useEffect(() => onFollowing(following), [onFollowing, following])
  useLayoutEffect(stick, [stick, axis, view.width])
  useLayoutEffect(() => {
    const element = scroller.current!
    const measure = () => setView({ left: element.scrollLeft, width: element.clientWidth })
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    return () => observer.disconnect()
  }, [scroller])

  useImperativeHandle(
    ref,
    () => ({
      show: ({ bars, at }) => {
        const element = scroller.current
        if (!element) return
        const from = xOf(axis, Math.min(at, ...bars.map(({ from }) => from)))
        const to = Math.max(from, ...bars.map((bar) => xOf(axis, endOf(bar, now))))
        const { scrollLeft, clientWidth } = element
        if (to > scrollLeft && from < scrollLeft + clientWidth) return
        element.scrollTo({ left: (from + to - clientWidth) / 2 })
      },
      resume,
    }),
    [scroller, axis, now, resume],
  )

  const [left, right] = [view.left - MARGIN, view.left + view.width + MARGIN]
  const marks = marksOf(axis, start, left, right)
  const lanes: Record<Lane, ReactNode[]> = { voice: [], text: [], reply: [], spoken: [], draft: [], actions: [] }
  // Backwards, as an action ends where the next one starts.
  let nextAction = Infinity
  for (let index = entries.length - 1; index >= 0; index--) {
    const { id, kind, label, timing, bars } = entries[index]
    for (const bar of bars) {
      const x = xOf(axis, bar.from)
      let width = Math.max(MIN_BAR_PX, xOf(axis, endOf(bar, now)) - x)
      if (bar.lane === 'actions') {
        width = Math.max(MIN_BAR_PX, Math.min(Math.max(ACTION_PX, width), nextAction - x - 2))
        nextAction = x
      }
      if (x + width < left || x > right) continue
      lanes[bar.lane].push(
        <TimelineBar
          key={id}
          id={id}
          look={bar.look}
          x={x}
          width={width}
          label={width < MIN_LABEL_PX || bar.lane === 'voice' ? '' : (names.get(id) ?? label)}
          title={[kind === 'phrase' ? `${label}, ${LANE_NAMES[bar.lane].toLowerCase()}` : label, timing]
            .filter(Boolean)
            .join(': ')}
          {...waitingOf(bar, x, width, (time) => xOf(axis, time), now)}
          selected={id === selected}
          onSelect={onSelect}
        />,
      )
    }
  }

  return (
    <div className="voice-timeline">
      <div className="voice-lane-names" aria-hidden>
        {LANES.map((lane) => (
          <span key={lane}>{LANE_NAMES[lane]}</span>
        ))}
      </div>
      <div
        ref={scroller}
        className="voice-timeline-scroller"
        role="group"
        aria-label="Timeline"
        onScroll={() => {
          onScroll()
          const { scrollLeft, clientWidth } = scroller.current!
          setView({ left: scrollLeft, width: clientWidth })
        }}
      >
        <div className="voice-timeline-track" style={{ width: axis.width }}>
          <div className="voice-ticks" aria-hidden>
            {marks.ticks.map(({ x, time }) => (
              <span key={`${time}-${x}`} style={{ left: x }}>
                {clock(time)}
              </span>
            ))}
          </div>
          {LANES.map((lane) => (
            <div key={lane} className="voice-lane">
              {lanes[lane]}
            </div>
          ))}
          {marks.cuts.map(({ x, width, quiet }) => (
            <div key={x} className="voice-cut" style={{ left: x, width }} title={`Nothing for ${roughly(quiet)}`}>
              <span>{roughly(quiet)}</span>
            </div>
          ))}
        </div>
      </div>
    </div>
  )
}

/** Where a bar's waiting part is in it, in px. */
function waitingOf({ waiting }: Bar, x: number, width: number, place: (time: number) => number, now: number) {
  if (!waiting) return { waitX: 0, waitWidth: 0 }
  const from = Math.max(0, place(waiting.from) - x)
  return { waitX: from, waitWidth: Math.min(width, place(endOf(waiting, now)) - x) - from }
}

const TimelineBar = memo(function TimelineBar({
  id,
  look,
  x,
  width,
  label,
  title,
  waitX,
  waitWidth,
  selected,
  onSelect,
}: {
  id: string
  look: Bar['look']
  x: number
  width: number
  label: string
  title: string
  waitX: number
  waitWidth: number
  selected: boolean
  onSelect: (id: string) => void
}) {
  // The list has the same entries for the keyboard, without a stop at each bar.
  return (
    <button
      type="button"
      tabIndex={-1}
      className={cx('voice-bar', `voice-bar--${look}`, selected && 'voice-bar--selected')}
      style={{ left: x, width }}
      title={title}
      aria-label={title}
      onClick={() => onSelect(id)}
    >
      {waitWidth > 0 && <i style={{ left: waitX, width: waitWidth }} aria-hidden />}
      {label && <span>{label}</span>}
    </button>
  )
})
