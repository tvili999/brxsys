import type { Ui, UiContext } from '@brxsys/client'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { api } from './api'
import { GeneratedUi } from './frame/GeneratedUi'
import { createMaking, fixable, type State } from './making'
import { Failure, Progress } from './Status'
import { UiMenu } from './UiMenu'

/** The UI `show` (`/show`): a UI made to order, as a block in a reply of the agent's. */
export function ShowUi({ ui }: { ui: Ui }) {
  const content = useRef<HTMLDivElement>(null)
  const [context, setContext] = useState<UiContext | null>(null)
  const [answered, setAnswered] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    ui.context().then(
      (context) => {
        setContext(context)
        if (context.answered) setAnswered(true)
      },
      (err: unknown) => setError(err instanceof Error ? err.message : String(err)),
    )
    return ui.onAnswered(() => setAnswered(true))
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
      {context && <Made context={context} answered={answered} />}
    </div>
  )
}

function Made({ context, answered }: { context: UiContext; answered: boolean }) {
  const [making] = useState(() => createMaking(api, context.reference))
  const state = useSyncExternalStore(making.subscribe, making.getState)
  /** The design that's on the page; until then the line about it is. */
  const [shown, setShown] = useState<number | null>(null)
  useEffect(() => making.follow(), [making])

  const ready = state.kind === 'ready' ? state : null
  return (
    <>
      <UiMenu
        status={<Status state={state} opening={ready !== null && shown !== ready.design} onRetry={making.retry} />}
        whyNotFixable={whyNotFixable(state, answered)}
        onFix={making.fix}
        onGoBack={ready?.canGoBack && !ready.busy && !answered ? making.goBack : undefined}
      />
      {ready && (
        <GeneratedUi
          key={ready.design}
          html={ready.html}
          styles={ready.styles}
          input={(context.params as { input?: unknown } | null)?.input}
          onStarted={() => setShown(ready.design)}
          onBroken={(error) => making.broken(ready.design, error)}
          onError={(error) => making.heardError(ready.design, error)}
        />
      )}
    </>
  )
}

function whyNotFixable(state: State, answered: boolean): string | null {
  if (answered) return 'It’s answered, so it stays as it is.'
  if (fixable(state) !== undefined) return null
  return state.kind === 'failed' ? 'There’s nothing to fix yet.' : 'Not while it’s being made.'
}

/** The line above the UI: what goes on with it, or what went wrong. */
function Status({ state, opening, onRetry }: { state: State; opening: boolean; onRetry: () => void }) {
  if (state.kind === 'failed') return <Failure message={state.message} onRetry={state.canRetry ? onRetry : undefined} />
  if (state.kind === 'making') {
    return <Progress text={state.fixing ? 'It didn’t work, correcting it…' : 'Making the UI…'} written={state.written} />
  }
  if (state.kind === 'loading' || opening) return <Progress text="Opening the UI…" />
  if (state.busy?.doing === 'fixing') return <Progress text="Fixing the UI…" written={state.busy.written} />
  if (state.busy) return <Progress text="Going back…" />
  return state.message === null ? null : <Failure message={state.message} />
}
