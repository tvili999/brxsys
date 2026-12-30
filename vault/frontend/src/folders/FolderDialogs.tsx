import { Button, Field, Input, Modal } from '@brxsys/ui-kit'
import { FolderPlus, Pencil } from '@brxsys/ui-kit/icons'
import { useId, useState } from 'react'
import { IGNORED } from '../inputs'
import type { FolderDialogs as Dialogs } from './useFolderDialogs'

export function FolderDialogs({ dialogs }: { dialogs: Dialogs }) {
  const { dialog, busy, error } = dialogs
  const form = useId()
  const naming = dialog?.kind === 'create' || dialog?.kind === 'rename' ? dialog : null
  const isNew = naming?.kind === 'create'
  const save = (name: string) => {
    if (naming?.kind === 'create') void dialogs.create(name, naming.parent)
    if (naming?.kind === 'rename') void dialogs.rename(naming.folder, name)
  }
  return (
    <Modal
      open={naming !== null}
      onClose={dialogs.cancel}
      className="folder-dialog"
      icon={isNew ? <FolderPlus /> : <Pencil />}
      title={isNew ? 'New folder' : 'Rename folder'}
      description={isNew ? naming.parent && `In ${naming.parent.path}` : naming?.folder.path}
      actions={
        <>
          <Button variant="ghost" disabled={busy} onClick={dialogs.cancel}>
            Cancel
          </Button>
          <Button variant="primary" type="submit" form={form} loading={busy}>
            {isNew ? 'Create' : 'Rename'}
          </Button>
        </>
      }
    >
      {naming && (
        <NameForm
          id={form}
          initial={naming.kind === 'rename' ? naming.folder.name : ''}
          error={error}
          busy={busy}
          onSave={save}
        />
      )}
    </Modal>
  )
}

function NameForm({
  id,
  initial,
  error,
  busy,
  onSave,
}: {
  id: string
  initial: string
  error: string | null
  busy: boolean
  onSave: (name: string) => void
}) {
  const [name, setName] = useState(initial)
  return (
    <form
      id={id}
      autoComplete="off"
      {...IGNORED}
      onSubmit={(event) => {
        event.preventDefault()
        onSave(name)
      }}
    >
      <Field label="Name" error={error}>
        <Input
          value={name}
          invalid={error !== null}
          readOnly={busy}
          onChange={(event) => setName(event.target.value)}
          onFocus={(event) => event.target.select()}
          autoComplete="off"
          {...IGNORED}
        />
      </Field>
    </form>
  )
}
