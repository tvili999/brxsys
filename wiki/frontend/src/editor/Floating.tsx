import { cx } from '@brxsys/ui-kit'
import type { EditorView } from 'prosemirror-view'
import { useLayoutEffect, useRef, type ReactNode, type Ref } from 'react'

/** The least room to the frame's edges, and between the text and what floats by it. */
const EDGE = 8
const GAP = 8
/** Below selected text on a touch screen, so the handles stay free. */
const HANDLE = 28

type Props = {
  view: EditorView
  /** The text it floats by. */
  from: number
  to: number
  /** Which side it's on while there's room. On touch screens it's always below, as the system's own
   * menu is above. */
  side: 'above' | 'below'
  className?: string
  label: string
  role?: string
  ref?: Ref<HTMLDivElement>
  onKeyDown?: (event: React.KeyboardEvent<HTMLDivElement>) => void
  children: ReactNode
}

/** Something floating by a place in the text, which it follows. */
export function Floating({ view, from, to, side, className, label, role = 'group', ref, onKeyDown, children }: Props) {
  const box = useRef<HTMLDivElement>(null)

  useLayoutEffect(() => {
    const place = () => {
      const element = box.current
      const page = view.dom.closest('.wk-page')
      if (!element || !page || view.isDestroyed || to > view.state.doc.content.size) return
      const start = view.coordsAtPos(from, 1)
      const end = view.coordsAtPos(to, -1)
      const touch = window.matchMedia('(pointer: coarse)').matches
      const frame = page.getBoundingClientRect()
      const top = frame.top + (page.querySelector('.wk-page-header')?.clientHeight ?? 0)
      const bottom = Math.min(frame.bottom, window.innerHeight)
      const { offsetWidth: width, offsetHeight: height } = element
      const above = start.top - GAP - height
      const below = end.bottom + (touch && side === 'above' ? HANDLE : GAP)
      const fits = { above: above >= top, below: below + height <= bottom - EDGE }
      const up = touch ? !fits.below && fits.above : side === 'above' ? fits.above : !fits.below && fits.above
      // Text taller than the frame: at its edge, over the text.
      const y = Math.max(top + EDGE, Math.min(up ? above : below, bottom - EDGE - height))
      const middle = start.top === end.top ? (start.left + end.left) / 2 - width / 2 : start.left
      // On the narrowest phones it's wider than the page's own margins leave: then only off the screen's edge.
      const x = Math.max(EDGE, Math.min(Math.max(frame.left + EDGE, middle), frame.right - EDGE - width))
      element.style.top = `${y}px`
      element.style.left = `${x}px`
      // Scrolled away with its text, unless it's in use.
      const away = end.bottom < top || start.top > bottom
      element.style.visibility = away && !element.contains(document.activeElement) ? 'hidden' : 'visible'
    }
    place()
    const observer = new ResizeObserver(place)
    if (box.current) observer.observe(box.current)
    observer.observe(view.dom)
    window.addEventListener('scroll', place, true)
    window.addEventListener('resize', place)
    return () => {
      observer.disconnect()
      window.removeEventListener('scroll', place, true)
      window.removeEventListener('resize', place)
    }
  })

  return (
    <div
      ref={(element) => {
        box.current = element
        if (typeof ref === 'function') ref(element)
        else if (ref) ref.current = element
      }}
      className={cx('wk-floating', className)}
      role={role}
      aria-label={label}
      onKeyDown={onKeyDown}
    >
      {children}
    </div>
  )
}
