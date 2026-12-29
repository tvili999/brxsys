import { useEffect, useState, type RefObject } from 'react'

/** The windows from this one up to the top: the on-screen keyboard changes the top one's visual
 * viewport, not that of the frame that this page is in. Only those of the system can be asked. */
function windows(): Window[] {
  const all: Window[] = [window]
  try {
    for (let now: Window = window; now !== now.parent && now.frameElement; ) all.push((now = now.parent))
  } catch {
    // What's around isn't the system's.
  }
  return all
}

/** How much of the window's bottom is under the on-screen keyboard, where that lies over the page. */
function hiddenBottom(all: Window[]): number {
  let bottom = window.innerHeight
  let visible = Infinity
  for (const [at, now] of all.entries()) {
    const { visualViewport: viewport, innerHeight } = now
    visible = Math.min(visible, viewport ? viewport.offsetTop + viewport.height : innerHeight)
    if (at === all.length - 1) break
    const top = now.frameElement!.getBoundingClientRect().top
    bottom += top
    visible += top
  }
  return Math.max(0, Math.round(bottom - visible))
}

/** While something in the element has the focus: how much of the window's bottom the keyboard hides. */
export function useKeyboard(element: RefObject<HTMLElement | null>): number {
  const [hidden, setHidden] = useState(0)
  useEffect(() => {
    const all = windows()
    let frame = 0
    const update = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => {
        const typing = element.current?.contains(document.activeElement) ?? false
        setHidden(typing ? hiddenBottom(all) : 0)
      })
    }
    const targets: EventTarget[] = all.flatMap(({ visualViewport }) => visualViewport ?? [])
    for (const target of targets) for (const type of ['resize', 'scroll']) target.addEventListener(type, update)
    document.addEventListener('focusin', update)
    document.addEventListener('focusout', update)
    return () => {
      cancelAnimationFrame(frame)
      for (const target of targets) for (const type of ['resize', 'scroll']) target.removeEventListener(type, update)
      document.removeEventListener('focusin', update)
      document.removeEventListener('focusout', update)
    }
  }, [element])
  return hidden
}
