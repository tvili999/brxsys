import type { Ui, UiContext } from '@brxsys/client'
import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react'

/** The most a UI in a sentence asks for, in px: a longer value is cut off. */
const MAX_INLINE_WIDTH = 360

/** What the chat shows this page with (null until it says), and why it didn't say. */
export function useUiContext(ui: Ui | null): { context: UiContext | null; error: string | null } {
  const [context, setContext] = useState<UiContext | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    ui?.context().then(setContext, (err: unknown) => setError(err instanceof Error ? err.message : String(err)))
  }, [ui])

  return { context, error }
}

/**
 * Tells the chat the size of the element the ref is on, once it's `ready`, and again when it
 * changes. The page is as wide as the chat made it, which cuts off a value in a sentence, so what's
 * cut off counts too: that's how it grows, and it stays cut off where there's no more room.
 */
export function useUiSize<T extends HTMLElement>(ui: Ui | null, ready: boolean): RefObject<T | null> {
  const content = useRef<T>(null)
  const tell = useRef(() => {})

  // After every render: a new value can need another width in a box that's as big as before.
  useLayoutEffect(() => {
    tell.current = () => {
      const element = content.current
      if (!ui || !ready || !element) return
      const { width, height } = element.getBoundingClientRect()
      const cut = [...element.querySelectorAll('.show-field--inline > .show-value')].reduce(
        (sum, value) => sum + value.scrollWidth - value.clientWidth,
        0,
      )
      ui.resize({ width: Math.min(width + cut, MAX_INLINE_WIDTH), height })
    }
    tell.current()
  })

  useEffect(() => {
    const element = content.current
    if (!ready || !element) return
    const observer = new ResizeObserver(() => tell.current())
    observer.observe(element)
    return () => observer.disconnect()
  }, [ready])

  return content
}
