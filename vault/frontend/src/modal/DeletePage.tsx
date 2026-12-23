import type { Modal } from '@brxsys/client'
import { Banner, Button } from '@brxsys/ui-kit'
import { useEffect, useRef, useState } from 'react'
import { api, ApiError, errorMessage, type TemporaryEntry } from '../api'
import { ModalContent } from './ModalContent'
import type { ModalPages } from './open'

/**
 * Deletes a temporary entry once the user says so. What it says about the entry is the vault's, not
 * the opener's, which may be any package.
 */
export function DeletePage({ modal, id }: { modal: Modal; id: string }) {
  const [entry, setEntry] = useState<TemporaryEntry | null>(null)
  const [failed, setFailed] = useState<{ title: string; message: string } | null>(null)
  const [busy, setBusy] = useState(false)
  /** Set at once, unlike the state: a double click comes before the next render. */
  const running = useRef(false)

  useEffect(() => {
    let cancelled = false
    api<TemporaryEntry[]>('temporary').then(
      (entries) => {
        if (cancelled) return
        const found = entries.find((entry) => entry.id === id)
        if (found) setEntry(found)
        else modal.close({ status: 'gone' } satisfies ModalPages['delete']['result'])
      },
      (err: unknown) => !cancelled && setFailed({ title: 'Couldn’t load it', message: errorMessage(err) }),
    )
    return () => {
      cancelled = true
    }
  }, [modal, id])

  const remove = async () => {
    if (running.current) return
    running.current = true
    setBusy(true)
    setFailed(null)
    let status: 'deleted' | 'gone' = 'deleted'
    try {
      await api(`temporary/${encodeURIComponent(id)}`, { method: 'DELETE' })
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) {
        setFailed({ title: 'Couldn’t delete it', message: errorMessage(err) })
        setBusy(false)
        running.current = false
        return
      }
      status = 'gone'
    }
    // It stays busy: the modal is closing.
    modal.close({ status } satisfies ModalPages['delete']['result'])
  }

  return (
    <ModalContent modal={modal} title="Delete it now?">
      {entry && (
        <div className="modal-text">
          <strong>{entry.description || 'No description'}</strong>
          <span>Its values are gone for good.</span>
        </div>
      )}
      {failed && <Banner title={failed.title}>{failed.message}</Banner>}
      <div className="modal-actions">
        {/* It has the focus, so that a key still pressed from opening the modal deletes nothing. */}
        <Button variant="ghost" autoFocus disabled={busy} onClick={() => modal.close()}>
          Cancel
        </Button>
        <Button variant="danger" loading={busy} disabled={!entry} onClick={() => void remove()}>
          Delete now
        </Button>
      </div>
    </ModalContent>
  )
}
