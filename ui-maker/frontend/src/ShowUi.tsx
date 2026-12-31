import type { Ui, UiContext } from '@brxsys/client'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { AnswerList } from './AnswerList'
import { createAnswering, type AnswerState } from './answering'
import { api } from './api'
import { GeneratedUi } from './frame/GeneratedUi'
import type { Schema } from './frame/misfit.js'
import { createMaking, fixable, type State } from './making'
import { Answered, Failure, Progress } from './Status'
import { UiMenu } from './UiMenu'

/** The UIs `show` and `ask`: a UI made to order, as a block in a reply of the agent's. */
export function ShowUi({ ui }: { ui: Ui }) {
  const content = useRef<HTMLDivElement>(null)
  const [context, setContext] = useState<UiContext | null>(null)
  /** What the user answered since the page was opened, here or on another one. */
  const [given, setGiven] = useState<{ answer: unknown } | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    ui.context().then(setContext, (err: unknown) => setError(err instanceof Error ? err.message : String(err)))
    return ui.onAnswered((answer) => setGiven({ answer }))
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
      {context && <Made ui={ui} context={context} given={given} />}
    </div>
  )
}

type MadeProps = { ui: Ui; context: UiContext; given: { answer: unknown } | null }

function Made({ ui, context, given }: MadeProps) {
  const { input, output } = (context.params ?? {}) as { input?: unknown; output?: Schema }
  const [making] = useState(() => createMaking(api, context.reference, context.answered))
  const [answering] = useState(() => {
    const answering = createAnswering(output ?? { type: 'object' }, ui.answer)
    if (context.answered) answering.heard(context.answer)
    return answering
  })
  const state = useSyncExternalStore(making.subscribe, making.getState)
  const answer = useSyncExternalStore(answering.subscribe, answering.getState)
  /** The design that's on the page; until then the line about it is. */
  const [shown, setShown] = useState<number | null>(null)
  /** The design that's on the page with the answer in it, and the one that can't show it. */
  const [locked, setLocked] = useState<number | null>(null)
  const [undrawn, setUndrawn] = useState<number | null>(null)
  useEffect(() => making.follow(), [making])
  useEffect(() => {
    if (!given || answering.getState().kind === 'answered') return
    answering.heard(given.answer)
    making.answeredElsewhere()
  }, [given, answering, making])

  const ready = state.kind === 'ready' ? state : null
  const answered = answer.kind === 'answered' ? answer : null
  const asList = answered !== null && (ready ? undrawn === ready.design : state.kind !== 'loading')
  // The one the user answered stays until the same with the answer can take its place.
  const showsOpen = answered ? !asList && shown === ready?.design && locked !== shown : true
  const isThere = asList || (ready !== null && (answered && !showsOpen ? locked : shown) === ready.design)

  const submit = async (design: number, value: unknown, byUser: boolean) => {
    const refused = await answering.submit(value, byUser)
    if (refused === null) making.answered(design)
    return refused
  }

  return (
    <>
      <UiMenu
        status={<Status state={state} answer={answer} opening={!isThere} onRetry={making.retry} />}
        whyNotFixable={whyNotFixable(state, answered !== null)}
        onFix={making.fix}
        onGoBack={ready?.canGoBack && !ready.busy && !answered ? making.goBack : undefined}
      />
      {ready && showsOpen && (
        <GeneratedUi
          key={ready.design}
          html={ready.html}
          styles={ready.styles}
          input={input}
          ask={output && { output }}
          inert={answered !== null}
          onStarted={() => setShown(ready.design)}
          onBroken={(error) => !answered && making.broken(ready.design, error)}
          onError={(error) => making.heardError(ready.design, error)}
          onSubmit={output && ((value, byUser) => submit(ready.design, value, byUser))}
        />
      )}
      {ready && answered && !asList && (
        <GeneratedUi
          key={`${ready.design} answered`}
          html={ready.html}
          styles={ready.styles}
          input={input}
          ask={output && { output, answer: answered.answer }}
          onStarted={() => setLocked(ready.design)}
          onBroken={() => setUndrawn(ready.design)}
        />
      )}
      {asList && <AnswerList answer={answered.answer} schema={output} />}
    </>
  )
}

function whyNotFixable(state: State, answered: boolean): string | null {
  if (answered) return 'It’s answered, so it stays as it is.'
  if (fixable(state) !== undefined) return null
  return state.kind === 'failed' ? 'There’s nothing to fix yet.' : 'Not while it’s being made.'
}

type StatusProps = { state: State; answer: AnswerState; opening: boolean; onRetry: () => void }

/** The line above the UI: what goes on with it, or what went wrong. */
function Status({ state, answer, opening, onRetry }: StatusProps) {
  if (answer.kind === 'answered' && !opening) return <Answered />
  if (state.kind === 'failed') return <Failure message={state.message} onRetry={state.canRetry ? onRetry : undefined} />
  if (state.kind === 'making') {
    return <Progress text={state.fixing ? 'It didn’t work, correcting it…' : 'Making the UI…'} written={state.written} />
  }
  if (state.kind === 'loading' || opening) return <Progress text="Opening the UI…" />
  if (answer.kind === 'sending') return <Progress text="Sending your answer…" />
  if (state.busy?.doing === 'fixing') return <Progress text="Fixing the UI…" written={state.busy.written} />
  if (state.busy) return <Progress text="Going back…" />
  return state.message === null ? null : <Failure message={state.message} />
}
