import { Banner, Button, Card, CardHeader, DescriptionList, Field, Input, Modal } from '@brxsys/ui-kit'
import { Save, Trash2 } from '@brxsys/ui-kit/icons'
import { useState, type FormEvent } from 'react'
import { api, ApiError, errorMessage, type Entry, type TemporaryEntry } from './api'
import { FieldValue } from './EntryDetails'
import { IGNORED, LITERAL } from './inputs'
import { formatExpiresIn } from './time'
import { cannotBeSaved, whyNot } from './unsupported'

/** The entries that delete themselves, each with its values, to keep or to delete now. */
export function Temporary({
  entries,
  now,
  onKept,
  onDeleted,
  onGone,
}: {
  entries: TemporaryEntry[]
  now: number
  onKept: (entry: Entry) => void
  onDeleted: () => void
  /** It turned out to have expired, or to have been deleted or kept elsewhere. */
  onGone: (entry: TemporaryEntry) => void
}) {
  return (
    <Card className="temporary">
      <CardHeader title="Temporary" description="These delete themselves when they expire." />
      <ul className="temporary-list">
        {entries.map((entry) => (
          <TemporaryItem
            key={entry.id}
            entry={entry}
            now={now}
            onKept={onKept}
            onDeleted={onDeleted}
            onGone={onGone}
          />
        ))}
      </ul>
    </Card>
  )
}

function TemporaryItem({
  entry,
  now,
  onKept,
  onDeleted,
  onGone,
}: {
  entry: TemporaryEntry
  now: number
  onKept: (entry: Entry) => void
  onDeleted: () => void
  /** It turned out to have expired, or to have been deleted or kept elsewhere. */
  onGone: (entry: TemporaryEntry) => void
}) {
  const [error, setError] = useState<string | null>(null)
  const [dialog, setDialog] = useState<'keep' | 'delete' | null>(null)
  const [busy, setBusy] = useState(false)
  const [name, setName] = useState('')
  const [keepError, setKeepError] = useState<string | null>(null)
  const title = entry.description || 'No description'
  const isLocked = cannotBeSaved(entry)
  const formId = `keep-${entry.id}`

  const close = () => {
    if (!busy) setDialog(null)
  }

  /** Shows an error with `show`, unless it's that the entry is gone: then there's nothing to show it on. */
  const fail = (err: unknown, show: (message: string) => void) => {
    if (err instanceof ApiError && err.status === 404) onGone(entry)
    else show(errorMessage(err))
  }

  const remove = async () => {
    setBusy(true)
    setError(null)
    try {
      await api(`temporary/${entry.id}`, { method: 'DELETE' })
      onDeleted()
    } catch (err) {
      fail(err, setError)
    } finally {
      setBusy(false)
      setDialog(null)
    }
  }

  const keep = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    setBusy(true)
    setKeepError(null)
    try {
      onKept(await api<Entry>(`temporary/${entry.id}/keep`, { method: 'POST', body: { name: name.trim() } }))
    } catch (err) {
      fail(err, setKeepError)
    } finally {
      setBusy(false)
    }
  }

  return (
    <li className="temporary-item">
      <div className="temporary-header">
        <div className="temporary-text">
          <span className="temporary-title">{title}</span>
          <span className="temporary-expiry" title={new Date(entry.expires_at).toLocaleString()}>
            Expires {formatExpiresIn(entry.expires_at, now)}
          </span>
          {isLocked && <span className="temporary-locked">{whyNot('kept')}</span>}
        </div>
        <div className="entry-actions">
          <Button size="sm" variant="soft-danger" icon={<Trash2 />} onClick={() => setDialog('delete')}>
            Delete now
          </Button>
          <Button
            size="sm"
            icon={<Save />}
            disabled={isLocked}
            onClick={() => {
              setName('')
              setKeepError(null)
              setDialog('keep')
            }}
          >
            Keep
          </Button>
        </div>
      </div>
      {error && <Banner title="Something went wrong">{error}</Banner>}
      <DescriptionList
        className="entry-field-list"
        items={entry.fields.map((field) => ({
          label: field.name,
          value: (
            <FieldValue
              path={`temporary/${entry.id}`}
              field={field}
              onError={(err) => (err === null ? setError(null) : fail(err, setError))}
              onGone={() => onGone(entry)}
            />
          ),
        }))}
      />
      <Modal
        open={dialog === 'delete'}
        onClose={close}
        icon={<Trash2 />}
        tone="rose"
        title="Delete it now?"
        description={`${title}: its values are gone for good.`}
        actions={
          <>
            <Button variant="ghost" disabled={busy} onClick={close}>
              Cancel
            </Button>
            <Button variant="danger" loading={busy} onClick={() => void remove()}>
              Delete now
            </Button>
          </>
        }
      />
      <Modal
        open={dialog === 'keep'}
        onClose={close}
        icon={<Save />}
        title="Keep this secret?"
        description="It becomes an ordinary secret everyone sees, and no longer expires."
        actions={
          <>
            <Button variant="ghost" disabled={busy} onClick={close}>
              Cancel
            </Button>
            <Button variant="primary" type="submit" form={formId} loading={busy}>
              Keep
            </Button>
          </>
        }
      >
        <form id={formId} autoComplete="off" {...IGNORED} onSubmit={(event) => void keep(event)}>
          <Field label="Name" hint="Lowercase letters, digits and dashes." error={keepError ?? undefined}>
            <Input
              mono
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="gitlab-login"
              required
              autoComplete="off"
              {...LITERAL}
              {...IGNORED}
            />
          </Field>
        </form>
      </Modal>
    </li>
  )
}
