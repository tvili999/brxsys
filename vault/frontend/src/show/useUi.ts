import type { Ui, UiContext, UiDisplay } from '@brxsys/client'
import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react'

/** The most a UI in a sentence asks for, in px: a longer value is cut off. */
const MAX_INLINE_WIDTH = 360

/** What the chat shows this page with (null until it says), and why it didn't say. */
export function useUiContext(ui: Ui | null): { context: UiContext | null; error: string | null } {
  const [context, setContext] = useState<UiContext | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!ui) return
    ui.context().then(setContext, (err: unknown) => setError(err instanceof Error ? err.message : String(err)))
    // The user may answer on another page, e.g. in a second tab.
    return ui.onAnswered((answer) => setContext((context) => context && { ...context, answered: true, answer }))
  }, [ui])

  return { context, error }
}

/**
 * Tells the chat the size of the element the ref is on, once it's `ready`, and again whenever what's
 * in it changes, whichever component changed it. Inline it asks for the width all of it needs, as
 * the page is only as wide as the chat made it before: that's how it grows, and a value is cut off
 * where there's no more room.
 */
export function useUiSize<T extends HTMLElement>(ui: Ui | null, ready: boolean, display: UiDisplay): RefObject<T | null> {
  const content = useRef<T>(null)

  useLayoutEffect(() => {
    const element = content.current
    if (!ui || !ready || !element) return
    const tell = () => {
      const { height } = element.getBoundingClientRect()
      if (display === 'block') return ui.resize({ height })
      ui.resize({ width: Math.min(neededWidth(element), MAX_INLINE_WIDTH), height })
    }
    tell()
    // The box may stay as big as it was when what's in it needs another width, so its size alone
    // doesn't tell. The attributes aren't watched: measuring changes the style.
    const changes = new MutationObserver(tell)
    changes.observe(element, { childList: true, characterData: true, subtree: true })
    const resizes = new ResizeObserver(tell)
    resizes.observe(element)
    document.fonts.addEventListener('loadingdone', tell)
    return () => {
      changes.disconnect()
      resizes.disconnect()
      document.fonts.removeEventListener('loadingdone', tell)
    }
  }, [ui, ready, display])

  return content
}

/** How wide the element would be with room for everything in it, in px. */
function neededWidth(element: HTMLElement): number {
  const { width, maxWidth } = element.style
  element.style.width = 'max-content'
  element.style.maxWidth = 'none'
  const needed = element.getBoundingClientRect().width
  element.style.width = width
  element.style.maxWidth = maxWidth
  return needed
}
