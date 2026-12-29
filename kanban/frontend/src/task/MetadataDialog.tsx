import { Button, Field, Input, Modal, Textarea } from '@brxsys/ui-kit'
import { Check, Copy, Tag, Trash2 } from '@brxsys/ui-kit/icons'
import { useId } from 'react'
import type { MetadataEditor } from './useMetadata'

/** Adds a value, or shows one whole, to copy, change or remove it. */
export function MetadataDialog({ editor }: { editor: MetadataEditor }) {
  const { draft, open, busy, problems, copied, change, close, save, remove, copy } = editor
  const form = useId()
  return (
    <Modal
      open={open}
      onClose={close}
      icon={<Tag />}
      title={draft.isNew ? 'Add metadata' : <span className="metadata-title">{draft.name}</span>}
      actions={
        <>
          {!draft.isNew && (
            <Button variant="soft-danger" className="metadata-remove" icon={<Trash2 />} disabled={busy} onClick={() => void remove()}>
              Remove
            </Button>
          )}
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button type="submit" form={form} variant="primary" loading={busy}>
            {draft.isNew ? 'Add' : 'Save'}
          </Button>
        </>
      }
    >
      <form
        id={form}
        className="metadata-form"
        onSubmit={(event) => {
          event.preventDefault()
          void save()
        }}
      >
        {draft.isNew && (
          <Field label="Name" hint="a–z, 0–9, “_”, “-” and “.”" error={problems.name}>
            <Input
              mono
              value={draft.name}
              invalid={!!problems.name}
              autoCapitalize="none"
              autoCorrect="off"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => change({ name: event.target.value })}
            />
          </Field>
        )}
        <Field label="Value" error={problems.value}>
          <Textarea
            value={draft.value}
            rows={draft.value.length > 200 ? 10 : 3}
            aria-invalid={!!problems.value || undefined}
            onChange={(event) => change({ value: event.target.value })}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) event.currentTarget.form?.requestSubmit()
            }}
          />
        </Field>
        {!draft.isNew && (
          <Button size="sm" variant="ghost" className="metadata-copy" icon={copied ? <Check /> : <Copy />} onClick={() => void copy()}>
            <span aria-live="polite">{copied ? 'Copied' : 'Copy value'}</span>
          </Button>
        )}
      </form>
    </Modal>
  )
}
