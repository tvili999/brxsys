import { Banner, Button, Field, Input, Modal, Select } from '@brxsys/ui-kit'
import { FolderInput, FolderPlus } from '@brxsys/ui-kit/icons'
import { useId, useState } from 'react'
import { IGNORED } from '../inputs'
import { FolderChoices } from './FolderChoices'
import { countOf, isOutside } from './moving'
import { folderChoices, type FolderNode, type Tree } from './tree'
import type { MoveSecrets } from './useMoveSecrets'

export function MoveSecretsDialog({ move, tree }: { move: MoveSecrets; tree: Tree }) {
  const { step, secrets, busy, error } = move
  const form = useId()
  const isNaming = step === 'naming'
  return (
    <Modal
      open={step !== 'closed'}
      onClose={move.cancel}
      className="folder-dialog"
      icon={isNaming ? <FolderPlus /> : <FolderInput />}
      title={isNaming ? `Move ${countOf(secrets)} to a new folder` : `Move ${countOf(secrets)}`}
      description={isNaming ? undefined : 'Pick the folder they go to.'}
      actions={
        isNaming ? (
          <>
            <Button variant="ghost" disabled={busy} onClick={move.ask}>
              Back
            </Button>
            <Button variant="primary" type="submit" form={form} loading={busy} disabled={secrets.length === 0}>
              Create and move
            </Button>
          </>
        ) : (
          <Button variant="ghost" disabled={busy} onClick={move.cancel}>
            Cancel
          </Button>
        )
      }
    >
      {step === 'picking' && (
        <div className="folder-dialog-content">
          {error && <Banner title="Couldn’t move them">{error}</Banner>}
          <button
            type="button"
            className="folder-choice"
            disabled={busy || secrets.length === 0}
            onClick={move.nameNewFolder}
          >
            <FolderPlus aria-hidden />
            New folder
          </button>
          <FolderChoices
            tree={tree}
            topLabel="No folder"
            canPick={(folder) => !busy && isOutside(secrets, folder)}
            onPick={(folder) => void move.moveTo(folder)}
          />
        </div>
      )}
      {isNaming && (
        <NewFolderForm
          id={form}
          tree={tree}
          error={error}
          busy={busy}
          onSave={(name, parent) => void move.moveToNew(name, parent)}
        />
      )}
    </Modal>
  )
}

function NewFolderForm({
  id,
  tree,
  error,
  busy,
  onSave,
}: {
  id: string
  tree: Tree
  error: string | null
  busy: boolean
  onSave: (name: string, parent: FolderNode | null) => void
}) {
  const [name, setName] = useState('')
  const [parent, setParent] = useState('')
  return (
    <form
      id={id}
      className="folder-dialog-content"
      autoComplete="off"
      {...IGNORED}
      onSubmit={(event) => {
        event.preventDefault()
        onSave(name, tree.byId.get(Number(parent)) ?? null)
      }}
    >
      <Field label="Name" error={error}>
        <Input
          autoFocus
          value={name}
          invalid={error !== null}
          readOnly={busy}
          onChange={(event) => setName(event.target.value)}
          autoComplete="off"
          {...IGNORED}
        />
      </Field>
      <Field label="Inside">
        <Select value={parent} disabled={busy} onChange={(event) => setParent(event.target.value)}>
          <option value="">Top level</option>
          {folderChoices(tree).map(({ folder }) => (
            <option key={folder.id} value={folder.id}>
              {folder.path}
            </option>
          ))}
        </Select>
      </Field>
    </form>
  )
}
