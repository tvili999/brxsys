import { getUi } from '@brxsys/client'
import { Banner, Button } from '@brxsys/ui-kit'
import { useCallback, useEffect, useRef, useState } from 'react'
import { api, errorMessage, type RequestAnswer, type SavedRequest } from '../api'
import { useUiContext, useUiSize } from '../show/useUi'
import { Answered } from './Answered'
import type { Params } from './params'
import { RequestForm } from './RequestForm'

/**
 * The UI `request` (`/request`): a form in the agent's reply for the credentials it asks for. The
 * values go to the vault only; the agent gets the answer the vault made, which has none of them.
 */
export function RequestUi() {
  const ui = getUi()
  const { context, error } = useUiContext(ui)
  /** Saved, but the chat hasn't taken the answer yet. */
  const [saved, setSaved] = useState<SavedRequest | null>(null)
  const [telling, setTelling] = useState(false)
  const [refused, setRefused] = useState<string | null>(null)
  const content = useUiSize<HTMLDivElement>(ui, context !== null || error !== null, 'block')
  const answer = context?.answered ? (context.answer as RequestAnswer | null) : null

  // The form takes one answer. When another page's was taken, what was saved here is no use to
  // anyone, and nobody would know of it.
  const discarded = useRef<string | null>(null)
  useEffect(() => {
    if (!saved || !answer || discarded.current === saved.id) return
    if (answer.status === 'saved' && answer.entry === saved.answer.entry) return
    discarded.current = saved.id
    const kind = saved.answer.expires_at ? 'temporary' : 'entries'
    api(`${kind}/${saved.id}`, { method: 'DELETE' }).catch((err: unknown) =>
      console.error("couldn't delete what was saved twice:", errorMessage(err)),
    )
  }, [saved, answer])

  const tell = useCallback(
    async (saved: SavedRequest) => {
      setSaved(saved)
      setTelling(true)
      setRefused(null)
      try {
        // The page hears of its own answer like of one given elsewhere.
        await ui?.answer(saved.answer)
      } catch (err) {
        setRefused(errorMessage(err))
      } finally {
        setTelling(false)
      }
    },
    [ui],
  )

  if (!ui) return <p>The agent shows this page in its chat.</p>
  const params = context?.params as Params | undefined

  return (
    <div ref={content} className="show--block">
      {error !== null && (
        <span className="show-error" role="alert">
          Couldn’t load the form: {error}
        </span>
      )}
      {params &&
        (context?.answered ? (
          <Answered title={params.title} answer={answer} />
        ) : saved ? (
          <div className="request-form">
            {refused === null ? (
              <span role="status">Saved. Telling the agent…</span>
            ) : (
              <>
                <Banner title="Saved, but the agent doesn’t know yet">{refused}</Banner>
                <span className="request-line">
                  It’s in the vault as <span className="bx-mono">{saved.answer.entry}</span>.
                </span>
                <div className="show-actions">
                  <Button size="sm" variant="primary" loading={telling} onClick={() => void tell(saved)}>
                    Tell the agent
                  </Button>
                </div>
              </>
            )}
          </div>
        ) : (
          <RequestForm
            params={params}
            onSaved={(saved) => void tell(saved)}
            onDecline={() => ui.answer({ status: 'declined' } satisfies RequestAnswer)}
          />
        ))}
    </div>
  )
}
