import type { Modal } from '@brxsys/client'
import { api, ApiError, type Entry } from '../api'
import { ModalContent } from './ModalContent'
import { NameForm } from './NameForm'
import type { ModalPages } from './open'

/** Makes a temporary entry an ordinary one, under the name the user gives it. */
export function KeepPage({ modal, id }: { modal: Modal; id: string }) {
  const close = (result: ModalPages['keep']['result']) => modal.close(result)
  return (
    <ModalContent modal={modal} title="Keep this secret">
      <NameForm
        hint="It becomes an ordinary secret everyone sees, and no longer expires. Lowercase letters, digits and dashes."
        action="Keep"
        onCancel={() => modal.close()}
        onName={async (name) => {
          try {
            const kept = await api<Entry>(`temporary/${encodeURIComponent(id)}/keep`, { method: 'POST', body: { name } })
            // Not the entry itself, which has the text fields' values.
            close({ status: 'kept', id: kept.id, name: kept.name })
          } catch (err) {
            if (!(err instanceof ApiError && err.status === 404)) throw err
            close({ status: 'gone' })
          }
        }}
      />
    </ModalContent>
  )
}
