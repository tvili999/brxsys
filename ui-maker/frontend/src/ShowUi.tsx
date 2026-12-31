import type { Ui, UiContext } from '@brxsys/client'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { api } from './api'
import { GeneratedUi } from './frame/GeneratedUi'
import { createMaking } from './making'
import { Failure, Progress } from './Status'

/** The UI `show` (`/show`): a UI made to order, as a block in a reply of the agent's. */
export function ShowUi({ ui }: { ui: Ui }) {
  const content = useRef<HTMLDivElement>(null)
  const [context, setContext] = useState<UiContext | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    ui.context().then(setContext, (err: unknown) => setError(err instanceof Error ? err.message : String(err)))
  }, [ui])

  useEffect(() => {
    const element = content.current!
    const observer = new ResizeObserver(() => ui.resize({ height: element.getBoundingClientRect().height }))
    observer.observe(element)
    return () => observer.disconnect()
  }, [ui])

  return (
    <div ref={content} className="show-ui">
      {error !== null && <Failure message={error} />}
      {error === null && !context && <Progress text="Opening the UI…" />}
      {context && <Made context={context} />}
    </div>
  )
}

function Made({ context }: { context: UiContext }) {
  const [making] = useState(() => createMaking(api, context.reference))
  const state = useSyncExternalStore(making.subscribe, making.getState)
  /** The design that's on the page; until then the line about it is. */
  const [shown, setShown] = useState<number | null>(null)
  useEffect(() => making.follow(), [making])

  if (state.kind === 'failed') {
    return <Failure message={state.message} onRetry={state.canRetry ? making.retry : undefined} />
  }
  if (state.kind === 'making') {
    const { fixing, written } = state
    return (
      <Progress
        text={fixing ? 'It didn’t work, correcting it…' : 'Making the UI…'}
        detail={written > 0 ? `${(written / 1_000).toFixed(1)} KB written` : undefined}
      />
    )
  }
  if (state.kind === 'loading') return <Progress text="Opening the UI…" />
  const { design, html, styles } = state
  return (
    <>
      {shown !== design && <Progress text="Opening the UI…" />}
      <GeneratedUi
        key={design}
        html={html}
        styles={styles}
        input={(context.params as { input?: unknown } | null)?.input}
        onStarted={() => setShown(design)}
        onBroken={(error) => making.broken(design, error)}
        onError={(error) => making.heardError(design, error)}
      />
    </>
  )
}
