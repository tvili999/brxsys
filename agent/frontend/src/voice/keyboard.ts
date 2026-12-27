import { useEffect, useState, type RefObject } from 'react'

/** The windows from this one up to the top: the page runs in the system's frame, and the on-screen
 * keyboard changes the top window's visual viewport, not the frame's. Same-origin only. */
function windows(): Window[] {
  const chain: Window[] = [window]
  try {
    for (let current: Window = window; current !== current.parent && current.frameElement; ) {
      current = current.parent
      chain.push(current)
    }
  } catch {
    // A cross-origin parent: what's below it is all we can see.
  }
  return chain
}

/** How much of the element's bottom is under the on-screen keyboard, in px. None where that resizes the
 * page (Chrome, as `interactive-widget=resizes-content` asks for): iOS lays it over the page. */
function hiddenBottom(element: HTMLElement): number {
  let bottom = element.getBoundingClientRect().bottom
  let visible = Infinity
  for (const current of windows()) {
    const viewport = current.visualViewport
    visible = Math.min(visible, viewport ? viewport.offsetTop + viewport.height : current.innerHeight)
    let frame: Element | null = null
    try {
      frame = current.frameElement
    } catch {
      // The same: go by what was seen so far.
    }
    if (!frame) break
    const offset = frame.getBoundingClientRect().top + frame.clientTop
    bottom += offset
    visible += offset
  }
  return Math.max(0, Math.round(bottom - visible))
}

/** While the user types in the panel: how much of its bottom the on-screen keyboard hides, and how
 * much of the card it's in is left above that, in px. */
export function useKeyboard(panel: RefObject<HTMLElement | null>, typing: boolean) {
  const [seen, setSeen] = useState({ hidden: 0, left: Infinity })
  useEffect(() => {
    if (!typing) return
    let frame = 0
    const update = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => {
        const element = panel.current
        if (!element) return
        const hidden = hiddenBottom(element)
        setSeen({ hidden, left: (element.parentElement?.clientHeight ?? Infinity) - hidden })
      })
    }
    const targets = windows().flatMap((win): EventTarget[] => (win.visualViewport ? [win, win.visualViewport] : [win]))
    for (const target of targets) {
      target.addEventListener('resize', update)
      target.addEventListener('scroll', update)
    }
    update()
    return () => {
      cancelAnimationFrame(frame)
      for (const target of targets) {
        target.removeEventListener('resize', update)
        target.removeEventListener('scroll', update)
      }
    }
  }, [panel, typing])
  return typing ? seen : { hidden: 0, left: Infinity }
}
