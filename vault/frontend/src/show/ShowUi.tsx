import { getUi } from '@brxsys/client'
import { LinkButton } from '@brxsys/ui-kit'
import { useCallback, useEffect, useState } from 'react'
import { api, ApiError, errorMessage, type Entry, type ShownEntry } from '../api'
import { EntryBlock, type Outcome } from './EntryBlock'
import { ShownField } from './ShownField'
import { useUiContext, useUiSize } from './useUi'

type Params = { entry: string; field?: string }

type State =
  | { status: 'loading' }
  | { status: 'failed'; error: string }
  /** It isn't in the vault, or not any more. */
  | { status: 'gone' }
  | { status: 'deleted' }
  /** Kept under this name, but it couldn't be loaded to show it. */
  | { status: 'kept'; name: string }
  | { status: 'shown'; entry: ShownEntry; kept?: boolean }

/** The least time until an entry that should have expired is asked for again, in ms. */
const RECHECK_AFTER = 5_000

/**
 * The UI `show` (`/show`): a secret in the agent's reply, for the user only. Its parameters say
 * which entry and maybe field (see `backend/src/show.rs`); the values are loaded when the user asks
 * for them, and nothing of them goes back to the chat.
 */
export function ShowUi() {
  const ui = getUi()
  const { context, error } = useUiContext(ui)
  const [state, setState] = useState<State>({ status: 'loading' })
  const params = context?.params as Params | undefined
  const name = params?.entry
  const field = params?.field

  const load = useCallback(async (): Promise<State> => {
    try {
      const entry = await api<ShownEntry>('show', { method: 'POST', body: { entry: name, field } })
      return { status: 'shown', entry }
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) return { status: 'gone' }
      return { status: 'failed', error: errorMessage(err) }
    }
  }, [name, field])

  useEffect(() => {
    if (name === undefined) return
    let cancelled = false
    void load().then((state) => !cancelled && setState(state))
    return () => {
      cancelled = true
    }
  }, [name, load])

  // The vault says when it's gone, as this device's clock may be off.
  const expiring = state.status === 'shown' ? state.entry : null
  useEffect(() => {
    if (!expiring?.expires_at) return
    let cancelled = false
    const left = new Date(expiring.expires_at).getTime() - Date.now()
    const timer = window.setTimeout(
      () =>
        void load().then((next) => {
          // Meanwhile it may have been kept or deleted here.
          if (!cancelled) setState((state) => (state.status === 'shown' && state.entry === expiring ? next : state))
        }),
      Math.max(left + 1_000, RECHECK_AFTER),
    )
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [expiring, load])

  const failed = error ?? (state.status === 'failed' ? state.error : null)
  const display = context?.display ?? 'inline'
  const content = useUiSize<HTMLDivElement>(ui, failed !== null || state.status !== 'loading', display)
  const onGone = useCallback(() => setState({ status: 'gone' }), [])

  const onOutcome = async (entry: ShownEntry, outcome: Outcome) => {
    if (outcome?.status === 'gone' || outcome?.status === 'deleted') return setState({ status: outcome.status })
    if (outcome?.status === 'kept') {
      const { id, name } = outcome
      // By its id: the user may have a personal entry of the same name.
      const kept = await api<Entry[]>('entries').then(
        (entries) => entries.find((entry) => entry.id === id),
        () => undefined,
      )
      if (!kept) return setState({ status: 'kept', name })
      const { description, fields } = kept
      const shown = { id, name, description, fields: fields.filter((one) => !field || one.name === field) }
      return setState({ status: 'shown', kept: true, entry: shown })
    }
    // Dismissed, maybe while the call was on its way: then it's gone after all.
    const next = await load()
    if (next.status !== 'gone') return
    setState((state) => (state.status === 'shown' && state.entry === entry ? next : state))
  }

  if (!ui) return <p>The agent shows this page in its chat.</p>
  const temporary = name?.startsWith('tmp-') ?? false

  const body = () => {
    if (failed !== null) {
      return (
        <span className="show-note" role="alert">
          <span className="show-error">Couldn’t load the secret{display === 'block' && `: ${failed}`}</span>
          {error === null && (
            <LinkButton
              onClick={() => {
                setState({ status: 'loading' })
                void load().then(setState)
              }}
            >
              Try again
            </LinkButton>
          )}
        </span>
      )
    }
    if (state.status === 'deleted') return <Note>Deleted from the vault</Note>
    if (state.status === 'kept') {
      return (
        <Note>
          Kept as <span className="bx-mono">{state.name}</span>, shared with everyone
        </Note>
      )
    }
    if (state.status === 'gone') {
      if (display === 'inline') return <Note>{temporary ? 'expired or deleted' : 'not in the vault any more'}</Note>
      return (
        <Note>
          {temporary
            ? 'This secret is gone: it expired, or was deleted or kept under another name.'
            : 'This secret isn’t in the vault any more.'}
        </Note>
      )
    }
    if (state.status !== 'shown') return <Note>…</Note>

    const { entry, kept = false } = state
    const path = `${entry.expires_at ? 'temporary' : 'entries'}/${entry.id}`
    if (display === 'block') {
      return (
        <EntryBlock
          key={path}
          entry={entry}
          path={path}
          kept={kept}
          onGone={onGone}
          onOutcome={(outcome) => void onOutcome(entry, outcome)}
        />
      )
    }
    const [only] = entry.fields
    // Which one the sentence means can't be told.
    if (entry.fields.length !== 1) return <Note>{entry.fields.map(({ name }) => name).join(', ')}</Note>
    return (
      <ShownField
        key={path}
        path={path}
        field={only}
        of={entry.name ?? entry.description}
        display="inline"
        onGone={onGone}
      />
    )
  }

  return (
    <div ref={content} className={`show show--${display}`}>
      {body()}
    </div>
  )
}

function Note({ children }: { children: React.ReactNode }) {
  return (
    <span className="show-note show-quiet" role="status">
      {children}
    </span>
  )
}
