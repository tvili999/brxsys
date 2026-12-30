import { Banner, Button, Field, Input, Modal } from '@brxsys/ui-kit'
import { Folder, FolderInput, FolderPlus, House, Pencil, Trash2 } from '@brxsys/ui-kit/icons'
import { useId, useState, type CSSProperties } from 'react'
import { IGNORED } from '../inputs'
import { canMoveInto, folderChoices, type FolderNode, type Tree } from './tree'
import type { FolderDialogs as Dialogs } from './useFolderDialogs'

export function FolderDialogs({ dialogs, tree }: { dialogs: Dialogs; tree: Tree }) {
  const { dialog } = dialogs
  const folderOf = (kind: 'rename' | 'move' | 'delete') => (dialog?.kind === kind ? dialog.folder : null)
  return (
    <>
      <NameDialog dialogs={dialogs} />
      <MoveDialog dialogs={dialogs} folder={folderOf('move')} tree={tree} />
      <DeleteDialog dialogs={dialogs} folder={folderOf('delete')} />
    </>
  )
}

function NameDialog({ dialogs }: { dialogs: Dialogs }) {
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

function MoveDialog({ dialogs, folder, tree }: { dialogs: Dialogs; folder: FolderNode | null; tree: Tree }) {
  const current = folder && (tree.byId.get(folder.id) ?? folder)
  const choices = [{ folder: null, depth: 0 }, ...folderChoices(tree)]
  return (
    <Modal
      open={folder !== null}
      onClose={dialogs.cancel}
      className="folder-dialog"
      icon={<FolderInput />}
      title={`Move “${folder?.name}”`}
      description="Pick where it goes, with everything in it."
      actions={
        <Button variant="ghost" disabled={dialogs.busy} onClick={dialogs.cancel}>
          Cancel
        </Button>
      }
    >
      {current && (
        <div className="folder-dialog-content">
          {dialogs.error && <Banner title="Couldn’t move it">{dialogs.error}</Banner>}
          <ul className="folder-choices" aria-label="Where to">
            {choices.map(({ folder: target, depth }) => (
              <li key={target?.id ?? 'top'}>
                <button
                  type="button"
                  className="folder-choice"
                  style={{ '--depth': depth } as CSSProperties}
                  title={target?.path}
                  disabled={dialogs.busy || !canMoveInto(current, target)}
                  onClick={() => void dialogs.move(current, target)}
                >
                  {target ? <Folder aria-hidden /> : <House aria-hidden />}
                  <span className="folder-choice-name">{target?.name ?? 'Top level'}</span>
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </Modal>
  )
}

function DeleteDialog({ dialogs, folder }: { dialogs: Dialogs; folder: FolderNode | null }) {
  const destination = folder?.parent ? `to “${folder.parent.path}”` : 'to the top level'
  return (
    <Modal
      open={folder !== null}
      onClose={dialogs.cancel}
      className="folder-dialog"
      icon={<Trash2 />}
      tone="rose"
      title={`Delete “${folder?.name}”?`}
      description={`What’s in this folder moves up ${destination}. No secret is deleted.`}
      actions={
        <>
          <Button variant="ghost" disabled={dialogs.busy} onClick={dialogs.cancel}>
            Cancel
          </Button>
          <Button variant="danger" loading={dialogs.busy} onClick={() => folder && void dialogs.remove(folder)}>
            Delete
          </Button>
        </>
      }
    >
      {dialogs.error && <Banner title="Couldn’t delete it">{dialogs.error}</Banner>}
    </Modal>
  )
}
