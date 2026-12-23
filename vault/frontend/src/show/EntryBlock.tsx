import { Banner, Button, DescriptionList, Field, Input } from '@brxsys/ui-kit'
import { Save, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react'
import { api, ApiError, errorMessage, type Entry, type ShownEntry } from '../api'
import { IGNORED, LITERAL } from '../inputs'
import { formatExpiresIn } from '../time'
import { ShownField } from './ShownField'

const REFRESH_EVERY = 30_000

/**
 * An entry as a block in the agent's reply. A temporary one can be kept or deleted here; both ask in
 * the block itself, as the chat's frame is too small for a dialog.
 */
export function EntryBlock({
  entry,
  path,
  kept,
  onKept,
  onDeleted,
  onGone,
}: {
  entry: ShownEntry
  /** The entry's in the API. */
  path: string
  /** It was a temporary one, which the user just kept. */
  kept: boolean
  onKept: (entry: Entry) => void
  onDeleted: () => void
  onGone: () => void
}) {
  const [now, setNow] = useState(() => Date.now())
  const [asking, setAsking] = useState<'keep' | 'delete' | null>(null)
  const [busy, setBusy] = useState(false)
  const [name, setName] = useState('')
  const [error, setError] = useState<string | null>(null)
  const keepButton = useRef<HTMLButtonElement>(null)
  const deleteButton = useRef<HTMLButtonElement>(null)

  const expires = entry.expires_at
  useEffect(() => {
    if (!expires) return
    const timer = window.setInterval(() => setNow(Date.now()), REFRESH_EVERY)
    return () => window.clearInterval(timer)
  }, [expires])

  const ask = (what: 'keep' | 'delete') => {
    setError(null)
    setAsking(what)
  }

  const cancel = () => {
    if (busy) return
    const button = asking === 'keep' ? keepButton : deleteButton
    setAsking(null)
    // Back to where the keyboard was, once the button is there again.
    window.setTimeout(() => button.current?.focus())
  }

  const send = async (action: () => Promise<void>) => {
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      await action()
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) onGone()
      else setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  const keep = (event: FormEvent) => {
    event.preventDefault()
    void send(async () => onKept(await api<Entry>(`${path}/keep`, { method: 'POST', body: { name: name.trim() } })))
  }

  const remove = () =>
    void send(async () => {
      await api(path, { method: 'DELETE' })
      onDeleted()
    })

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== 'Escape') return
    event.preventDefault()
    cancel()
  }

  return (
    <section className="show-entry" aria-label={entry.description || entry.name || 'Secret'}>
      <div className="show-header">
        <span className="show-title">{entry.description || entry.name || 'Secret'}</span>
        {expires && (
          <span className="show-quiet" title={new Date(expires).toLocaleString()}>
            Expires {formatExpiresIn(expires, now)}
          </span>
        )}
        {kept ? (
          <span className="show-quiet" role="status">
            Kept as <span className="bx-mono">{entry.name}</span>, shared with everyone
          </span>
        ) : (
          entry.name && entry.description && <span className="show-quiet bx-mono">{entry.name}</span>
        )}
      </div>
      <DescriptionList
        className="show-fields"
        items={entry.fields.map((field) => ({
          label: field.name,
          value: <ShownField key={field.id} path={path} field={field} display="block" onGone={onGone} />,
        }))}
      />
      {expires && asking === null && (
        <div className="show-actions">
          <Button ref={keepButton} size="sm" icon={<Save />} onClick={() => ask('keep')}>
            Keep
          </Button>
          <Button
            ref={deleteButton}
            size="sm"
            variant="soft-danger"
            icon={<Trash2 />}
            onClick={() => ask('delete')}
          >
            Delete now
          </Button>
        </div>
      )}
      {asking === 'keep' && (
        <form className="show-ask" autoComplete="off" {...IGNORED} onSubmit={keep} onKeyDown={onKeyDown}>
          <Field
            label="Keep it as"
            hint="It becomes an ordinary secret everyone sees, and no longer expires. Lowercase letters, digits and dashes."
            error={error ?? undefined}
          >
            <Input
              mono
              autoFocus
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="gitlab-login"
              required
              autoComplete="off"
              {...LITERAL}
              {...IGNORED}
            />
          </Field>
          <div className="show-actions">
            <Button size="sm" variant="primary" type="submit" loading={busy}>
              Keep
            </Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={cancel}>
              Cancel
            </Button>
          </div>
        </form>
      )}
      {asking === 'delete' && (
        <div className="show-ask" role="group" aria-label="Delete it now?" onKeyDown={onKeyDown}>
          {error && <Banner title="Couldn’t delete it">{error}</Banner>}
          <span>Delete it now? Its values are gone for good.</span>
          <div className="show-actions">
            <Button size="sm" variant="danger" autoFocus loading={busy} onClick={remove}>
              Delete now
            </Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={cancel}>
              Cancel
            </Button>
          </div>
        </div>
      )}
    </section>
  )
}
