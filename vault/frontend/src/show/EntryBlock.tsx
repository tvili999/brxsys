import { Banner, Button, DescriptionList } from '@brxsys/ui-kit'
import { Save, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'
import { errorMessage, type ShownEntry } from '../api'
import { openPage, type ModalPages } from '../modal/open'
import { formatExpiresIn } from '../time'
import { cannotBeSaved, whyNot } from '../unsupported'
import { ShownField } from './ShownField'

const REFRESH_EVERY = 30_000

/** How the modal for keeping or deleting the entry ended: null when the user dismissed it. */
export type Outcome = ModalPages['keep' | 'delete']['result'] | null

/**
 * An entry as a block in the agent's reply. A temporary one can be kept or deleted: both in a system
 * modal of their own, which makes the call.
 */
export function EntryBlock({
  entry,
  path,
  kept,
  onOutcome,
  onGone,
}: {
  entry: ShownEntry
  /** The entry's in the API. */
  path: string
  /** It was a temporary one, which the user just kept. */
  kept: boolean
  onOutcome: (outcome: Outcome) => void
  onGone: () => void
}) {
  const [now, setNow] = useState(() => Date.now())
  const [error, setError] = useState<string | null>(null)
  /** A modal is open or about to: a double click mustn't open two. */
  const asking = useRef(false)
  const isLocked = cannotBeSaved(entry)

  const expires = entry.expires_at
  useEffect(() => {
    if (!expires) return
    const timer = window.setInterval(() => setNow(Date.now()), REFRESH_EVERY)
    return () => window.clearInterval(timer)
  }, [expires])

  const ask = async (page: 'keep' | 'delete', button: HTMLElement) => {
    if (asking.current) return
    asking.current = true
    setError(null)
    try {
      onOutcome(await openPage(page, { id: entry.id }, button))
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      asking.current = false
    }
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
      {error !== null && <Banner title="Something went wrong">{error}</Banner>}
      {expires && isLocked && <span className="show-quiet">{whyNot('kept')}</span>}
      {expires && (
        <div className="show-actions">
          <Button size="sm" icon={<Save />} disabled={isLocked} onClick={(event) => void ask('keep', event.currentTarget)}>
            Keep
          </Button>
          <Button
            size="sm"
            variant="soft-danger"
            icon={<Trash2 />}
            onClick={(event) => void ask('delete', event.currentTarget)}
          >
            Delete now
          </Button>
        </div>
      )}
    </section>
  )
}
