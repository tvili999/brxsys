import { useEffect, useState } from 'react'
import { appUrl } from '../modals'
import { session } from '../session'
import { useChatUi, useUiContext, useUiSize } from './useUi'

/**
 * The UI `value` (`/ui/value`): a value of the app, in the middle of a sentence of the agent's. Its
 * parameters are in `backend/src/ui.rs`.
 */
export function ValueUi() {
  const ui = useChatUi()
  const { context, error } = useUiContext(ui)
  const [value, setValue] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  const content = useUiSize<HTMLSpanElement>(ui, value !== null || failed || error !== null)
  const name = (context?.params as { name: string } | undefined)?.name

  // As the user looking, like any call of a page.
  useEffect(() => {
    if (!name) return
    let cancelled = false
    session
      .fetch(appUrl(`api/values/${encodeURIComponent(name)}`))
      .then((res) => (res.ok ? (res.json() as Promise<{ value: string }>) : Promise.reject(new Error())))
      .then(({ value }) => !cancelled && setValue(value))
      .catch(() => !cancelled && setFailed(true))
    return () => {
      cancelled = true
    }
  }, [name])

  if (!ui) return <p>The agent shows this page in its chat.</p>
  return (
    <span ref={content} className="value-ui" title={name} data-testid="value">
      {error !== null || failed ? 'not available' : (value ?? '…')}
    </span>
  )
}
