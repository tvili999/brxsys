import { useCallback, useEffect, useLayoutEffect, useRef } from 'react'

/** How close to the end counts as there when the user comes back to it, in px. */
const NEAR_PX = 24
/** How long after a finger, wheel or key a scroll is still theirs (it goes on by itself), in ms. */
const INPUT_MS = 1_000
/** Keys that scroll up. */
const UP_KEYS = new Set(['ArrowUp', 'PageUp', 'Home'])

/**
 * Keeps a scroller at its end as it grows, or gets shorter, unless the user scrolled up in it: then it
 * stays there, until they're back at the end. What's added above the first item leaves what's in view
 * where it is.
 *
 * `content` is the scroller's only child, and `first` tells its first item. `follow` is for when what's
 * in it changes.
 */
export function useFollow(first: number | undefined) {
  const scroller = useRef<HTMLDivElement>(null)
  const content = useRef<HTMLDivElement>(null)
  const stuck = useRef(true)
  const touching = useRef(false)
  const lastInput = useRef(-Infinity)
  /** The scroller as it was seen last: when its sizes changed since, the browser may have moved it. */
  const last = useRef({ top: 0, height: 0, room: 0, first })

  const note = useCallback((element: HTMLElement) => {
    last.current = {
      ...last.current,
      top: element.scrollTop,
      height: element.scrollHeight,
      room: element.clientHeight,
    }
  }, [])

  const follow = useCallback(() => {
    const element = scroller.current
    // Hidden, it has no place to keep; and a finger on it would be fought.
    if (!element || element.clientHeight === 0 || touching.current) return
    if (stuck.current) element.scrollTop = element.scrollHeight
    note(element)
  }, [note])

  useLayoutEffect(() => {
    const element = scroller.current
    const { first: before, top, height } = last.current
    last.current.first = first
    if (!element || stuck.current || first === undefined || before === undefined || first >= before) return
    element.scrollTop = top + element.scrollHeight - height
    note(element)
  }, [first, note])

  useEffect(() => {
    const element = scroller.current
    const inner = content.current
    if (!element || !inner) return
    const input = () => (lastInput.current = performance.now())
    const leave = () => {
      input()
      if (element.scrollTop > 0) stuck.current = false
    }
    const onScroll = () => {
      const { scrollTop: top, scrollHeight: height, clientHeight: room } = element
      if (room === 0) return
      const was = last.current
      const distance = height - top - room
      const users =
        touching.current ||
        performance.now() - lastInput.current < INPUT_MS ||
        (height === was.height && room === was.room)
      if (distance <= 1 || (top > was.top && distance <= NEAR_PX)) stuck.current = true
      else if (top < was.top && users) stuck.current = false
      note(element)
    }
    // At once, before the next words would take it back to the end.
    const onWheel = (event: WheelEvent) => {
      if (event.deltaY < 0 && !event.ctrlKey) leave()
    }
    const onKey = (event: KeyboardEvent) => {
      if (UP_KEYS.has(event.key)) leave()
    }
    const onRelease = (event: Event) => {
      if (!touching.current || (event as TouchEvent).touches.length > 0) return
      input()
      touching.current = false
    }
    const onTouch = ({ target }: TouchEvent) => {
      input()
      touching.current = true
      // The end goes to what was touched, also once that's gone from the page: the words being said
      // become a phrase. It doesn't get to the window then.
      target?.addEventListener('touchend', onRelease, { once: true })
      target?.addEventListener('touchcancel', onRelease, { once: true })
    }
    element.addEventListener('scroll', onScroll, { passive: true })
    element.addEventListener('wheel', onWheel, { passive: true })
    element.addEventListener('keydown', onKey)
    element.addEventListener('touchstart', onTouch, { passive: true })
    window.addEventListener('touchend', onRelease, true)
    window.addEventListener('touchcancel', onRelease, true)
    const observer = new ResizeObserver(follow)
    observer.observe(element)
    observer.observe(inner)
    return () => {
      element.removeEventListener('scroll', onScroll)
      element.removeEventListener('wheel', onWheel)
      element.removeEventListener('keydown', onKey)
      element.removeEventListener('touchstart', onTouch)
      window.removeEventListener('touchend', onRelease, true)
      window.removeEventListener('touchcancel', onRelease, true)
      observer.disconnect()
    }
  }, [follow, note])

  return { scroller, content, follow }
}
