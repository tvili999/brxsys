import {
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type MouseEvent,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
} from 'react'

/** Where the panel goes: beside the conversation, or, where that would leave both too little, in a sheet
 * below it. On a phone on its side the sheet stands beside it, as tall as the page (see voice.css). */
export type Layout = 'wide' | 'sheet' | 'side'

/** Under the kit's tablet breakpoint. */
const NARROW = '(width < 960px)'
const ON_ITS_SIDE = '(640px <= width < 960px) and (height < 480px)'

const layoutNow = (): Layout =>
  window.matchMedia(ON_ITS_SIDE).matches ? 'side' : window.matchMedia(NARROW).matches ? 'sheet' : 'wide'

function follow(listener: () => void) {
  const media = [NARROW, ON_ITS_SIDE].map((query) => window.matchMedia(query))
  for (const query of media) query.addEventListener('change', listener)
  return () => {
    for (const query of media) query.removeEventListener('change', listener)
  }
}

export const useLayout = () => useSyncExternalStore(follow, layoutNow)

/** How tall the sheet is: only a bar, about half the page, or nearly all of it. */
export type Height = 'bar' | 'half' | 'full'

const HEIGHTS: readonly Height[] = ['bar', 'half', 'full']
const BAR_PX = 76
const HALF = 0.54
/** On a small phone half is a bit more, for a question with its answer, as long as the session keeps some
 * lines. */
const HALF_PX = 380
const HALF_ABOVE_PX = 190
/** What stays of the session above the tallest: its title, and a strip that says there's more. */
const ABOVE_PX = 80

/** Each as a CSS length, of the card's height. */
export const CSS_HEIGHTS: Record<Height, string> = {
  bar: `calc(${BAR_PX}px + env(safe-area-inset-bottom))`,
  half: `max(${HALF * 100}%, min(${HALF_PX}px, 100% - ${HALF_ABOVE_PX}px))`,
  full: `calc(100% - ${ABOVE_PX}px)`,
}

/** The tallest and the lowest it can be dragged to, in a card that's so tall, in px. */
export const limitsIn = (room: number) => ({ min: BAR_PX, max: Math.max(BAR_PX, room - ABOVE_PX) })

/** How far a flick goes on after the finger left, in ms at its speed. */
const FLICK_MS = 200

/** Dragged this far it goes on to the next height, though the one it had is nearer, in px. */
const MEANT_PX = 60

/** Where the sheet comes to rest when it's dragged from one of its heights and let go at another, in px,
 * while it grows so fast, in px/ms. */
export function restingAt(from: Height, height: number, speed: number, room: number): Height {
  const goal = height + speed * FLICK_MS
  const half = Math.max(room * HALF, Math.min(HALF_PX, room - HALF_ABOVE_PX))
  const px: Record<Height, number> = { bar: BAR_PX, half, full: room - ABOVE_PX }
  const nearest = HEIGHTS.reduce((best, other) => (Math.abs(px[other] - goal) < Math.abs(px[best] - goal) ? other : best))
  const moved = height - px[from]
  // Unless it was flicked back.
  const meant = Math.abs(moved) >= MEANT_PX && moved * speed >= 0
  return nearest === from && meant ? step(from, moved > 0 ? 1 : -1) : nearest
}

/** The next height up (1) or down (-1), if there is one. */
export const step = (height: Height, by: 1 | -1): Height => HEIGHTS[HEIGHTS.indexOf(height) + by] ?? height

const HEIGHT_KEY = 'agent.voice-height'

/** The height the user left it at, on this device. */
export function readHeight(): Height {
  try {
    const stored = localStorage.getItem(HEIGHT_KEY)
    return HEIGHTS.find((height) => height === stored) ?? 'half'
  } catch {
    return 'half'
  }
}

export function writeHeight(height: Height) {
  try {
    localStorage.setItem(HEIGHT_KEY, height)
  } catch {
    // Only remembered for this visit.
  }
}

/** How far the pointer moves before it drags rather than taps, in px. */
const DRAG_PX = 6
/** Without a move for so long, the finger holds still, in ms: it doesn't flick. */
const HOLD_MS = 100
/** Up to so much more than the bar, a sheet that's dragged looks like the bar, in px. */
const BAR_REACH_PX = 60

type Drag = {
  pointer: number
  /** Where it began, and how tall the sheet and its card were. */
  y: number
  height: number
  room: number
  moving: boolean
  last: { y: number; at: number }
  /** In px/ms, up. */
  speed: number
  /** Stops listening for the pointer. */
  done: () => void
}

/** The height of the panel as a sheet, which is dragged by what's in a `voice-grip`. It rests at one of
 * its heights, and that's remembered; dragging never closes it. */
export function useSheet(panel: RefObject<HTMLElement | null>, enabled: boolean) {
  const [height, setHeight] = useState(readHeight)
  /** Its height in px while it's dragged. */
  const [dragged, setDragged] = useState<number | null>(null)
  const drag = useRef<Drag | null>(null)
  /** The drag that just ended isn't also a click on what's under it. */
  const swallow = useRef(false)

  const rest = (height: Height) => {
    setHeight(height)
    writeHeight(height)
  }

  const heightAt = ({ y, height, room }: Drag, clientY: number) => {
    const { min, max } = limitsIn(room)
    return Math.min(max, Math.max(min, height + y - clientY))
  }

  useEffect(() => () => drag.current?.done(), [])

  const onMove = ({ pointerId, clientY, timeStamp }: PointerEvent) => {
    const now = drag.current
    if (!now || now.pointer !== pointerId) return
    if (!now.moving) {
      if (Math.abs(clientY - now.y) < DRAG_PX) return
      now.moving = true
      panel.current?.setPointerCapture(pointerId)
    }
    const took = timeStamp - now.last.at
    if (took > 0) now.speed = (now.last.y - clientY) / took
    now.last = { y: clientY, at: timeStamp }
    setDragged(heightAt(now, clientY))
  }

  const onUp = ({ type, pointerId, clientY, timeStamp }: PointerEvent) => {
    const now = drag.current
    if (!now || now.pointer !== pointerId) return
    drag.current = null
    now.done()
    setDragged(null)
    // When the system took the pointer, it goes back to the height it had.
    if (!now.moving || type === 'pointercancel') return
    swallow.current = true
    window.setTimeout(() => (swallow.current = false))
    const speed = timeStamp - now.last.at > HOLD_MS ? 0 : now.speed
    rest(restingAt(height, heightAt(now, clientY), speed, now.room))
  }

  const handlers = {
    onPointerDown: (event: ReactPointerEvent) => {
      swallow.current = false
      const { target, pointerId, clientY, timeStamp } = event
      const element = panel.current
      const card = element?.parentElement
      if (!enabled || !element || !card || !event.isPrimary || event.button !== 0) return
      if (!(target instanceof Element) || !target.closest('.voice-grip')) return
      drag.current?.done()
      const { paddingTop, paddingBottom } = getComputedStyle(card)
      // On the window: a fast pointer is off the sheet before it's known to drag.
      const listening = new AbortController()
      const { signal } = listening
      window.addEventListener('pointermove', onMove, { signal })
      window.addEventListener('pointerup', onUp, { signal })
      window.addEventListener('pointercancel', onUp, { signal })
      drag.current = {
        pointer: pointerId,
        y: clientY,
        height: element.getBoundingClientRect().height,
        room: card.clientHeight - parseFloat(paddingTop) - parseFloat(paddingBottom),
        moving: false,
        last: { y: clientY, at: timeStamp },
        speed: 0,
        done: () => listening.abort(),
      }
    },
    onClickCapture: (event: MouseEvent) => {
      if (!swallow.current) return
      swallow.current = false
      event.preventDefault()
      event.stopPropagation()
    },
  }

  const looksLikeBar = dragged === null ? height === 'bar' : dragged < BAR_PX + BAR_REACH_PX
  return {
    height,
    dragged: enabled ? dragged : null,
    /** What it looks like now; null when it's no sheet. */
    shown: enabled ? (looksLikeBar ? 'bar' : 'open') : null,
    setHeight: rest,
    /** More than the bar for now, which isn't remembered. */
    raise: () => setHeight((height) => (height === 'bar' ? 'half' : height)),
    handlers,
  }
}
