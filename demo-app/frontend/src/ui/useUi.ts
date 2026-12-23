import { getUi, type Ui, type UiContext } from '@brxsys/client'
import { useEffect, useRef, useState, type RefObject } from 'react'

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
 * Tells the chat the size of the element the ref is on, now and whenever it changes. Put it on the
 * content once there's something to see: the UI shows from then on.
 */
export function useUiSize<T extends HTMLElement>(ui: Ui | null, ready: boolean): RefObject<T | null> {
  const content = useRef<T>(null)

  useEffect(() => {
    const element = content.current
    if (!ui || !ready || !element) return
    const observer = new ResizeObserver(() => {
      const { width, height } = element.getBoundingClientRect()
      ui.resize({ width, height })
    })
    observer.observe(element)
    return () => observer.disconnect()
  }, [ui, ready])

  return content
}

/** The page's ui, null when it isn't shown in the chat; without the background of the app's pages. */
export function useChatUi(): Ui | null {
  useEffect(() => document.documentElement.classList.add('chat-ui-page'), [])
  return getUi()
}
