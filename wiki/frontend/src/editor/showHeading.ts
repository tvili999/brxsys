import type { EditorView } from 'prosemirror-view'
import { findAnchor } from '../anchors'

/** How long what loads above the heading may still push it away, in ms. */
const SETTLE_MS = 4000
const MOVES = ['wheel', 'touchstart', 'pointerdown', 'keydown'] as const

/**
 * Scrolls to a heading, and marks it for a moment. It's kept in view while images and diagrams above it
 * load, until the page is touched. Returns how to stop that; nothing happens if the heading is gone.
 */
export function showHeading(view: EditorView, anchor: string): () => void {
  const pos = findAnchor(view.state.doc, anchor)
  const heading = pos === null ? null : view.nodeDOM(pos)
  if (!(heading instanceof HTMLElement)) return () => {}
  const scroll = () => heading.scrollIntoView({ block: 'start' })
  scroll()
  heading.animate([{ backgroundColor: 'var(--bx-accent-soft)' }, { backgroundColor: 'transparent' }], { duration: 1800, easing: 'ease-in' })

  const resized = new ResizeObserver(scroll)
  resized.observe(view.dom)
  const stop = () => {
    resized.disconnect()
    window.clearTimeout(timer)
    for (const move of MOVES) window.removeEventListener(move, stop, true)
  }
  const timer = window.setTimeout(stop, SETTLE_MS)
  for (const move of MOVES) window.addEventListener(move, stop, { capture: true, passive: true })
  return stop
}
