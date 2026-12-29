import { useCallback, useRef, useState } from 'react'

/** Keeps `box` scrolled to its end, along `axis`, until the user scrolls back; it goes on once they're
 * at the end again. `stick` is to be called when what's in the box, or its size, changed. */
export function useFollow(axis: 'x' | 'y') {
  const box = useRef<HTMLDivElement>(null)
  const [following, setFollowing] = useState(true)
  /** The same, known before the next render: one that comes first mustn't scroll them back. */
  const follows = useRef(true)
  const last = useRef(0)

  const follow = useCallback((on: boolean) => {
    follows.current = on
    setFollowing(on)
  }, [])

  const stick = useCallback(() => {
    const element = box.current
    if (!element || !follows.current) return
    element.scrollTo(axis === 'x' ? { left: element.scrollWidth } : { top: element.scrollHeight })
    last.current = axis === 'x' ? element.scrollLeft : element.scrollTop
  }, [axis])

  const onScroll = useCallback(() => {
    const element = box.current
    if (!element) return
    const [at, end] =
      axis === 'x'
        ? [element.scrollLeft, element.scrollWidth - element.clientWidth]
        : [element.scrollTop, element.scrollHeight - element.clientHeight]
    if (end - at <= 2) follow(true)
    else if (at < last.current) follow(false)
    last.current = at
  }, [axis, follow])

  /** Goes to the end, and follows again. */
  const resume = useCallback(() => {
    follow(true)
    stick()
  }, [follow, stick])

  return { box, following, stick, onScroll, resume }
}
