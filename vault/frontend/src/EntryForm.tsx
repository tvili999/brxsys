import {
  Banner,
  Button,
  Card,
  CardHeader,
  Field,
  formatBytes,
  IconButton,
  Input,
  Select,
  Textarea,
} from '@brxsys/ui-kit'
import { Eye, EyeOff, Paperclip, Plus, X } from '@brxsys/ui-kit/icons'
import { useRef, useState, type FocusEvent, type FormEvent } from 'react'
import { api, errorMessage, MAX_FILE, readBase64, type Entry, type EntryInput, type FieldInput, type Kind } from './api'
import { chosenFolder, folderToSave, type PickedFolder } from './folders/picked'
import { folderChoices, type Tree } from './folders/tree'
import { IGNORED, LITERAL } from './inputs'
import { isSupported } from './unsupported'

type Row = {
  key: number
  /** The field it was, when editing; a value left empty keeps the field's own. */
  id?: string
  name: string
  kind: Kind
  value: string
  file: File | null
  /** The stored file's name and size, when there is one. */
  stored?: { name: string; size: number }
  shown: boolean
}

/**
 * Keeps the focused control in view when the keyboard leaves the page only a few lines: WebKit
 * doesn't scroll a field focused with Tab or the keyboard's arrows into view inside the frame, and a
 * textarea taller than what's left is kept with its top (where typing starts) on screen. Only this
 * page scrolls: scrollIntoView would also scroll the system's page around the frame. Only on phones
 * (the ui-kit's phone breakpoint, as in index.css) and touch screens, where the keyboard covers the
 * page, so a desktop mouse click behaves as before.
 */
function keepInView(event: FocusEvent<HTMLFormElement>) {
  if (!window.matchMedia('(width < 640px), (pointer: coarse)').matches) return
  const control = event.target
  if (!(control instanceof HTMLInputElement || control instanceof HTMLTextAreaElement || control instanceof HTMLSelectElement)) {
    return
  }
  requestAnimationFrame(() => {
    if (document.activeElement !== control) return
    const { top, bottom, height } = control.getBoundingClientRect()
    const margin = Math.min(4, Math.max(0, (window.innerHeight - height) / 2))
    if (top < margin) {
      window.scrollBy(0, top - margin)
    } else if (bottom > window.innerHeight - margin) {
      window.scrollBy(0, Math.min(bottom - window.innerHeight + margin, top - margin))
    }
  })
}

let nextKey = 0
const newRow = (row: Partial<Row> = {}): Row => ({
  key: nextKey++,
  name: '',
  kind: 'secret',
  value: '',
  file: null,
  shown: false,
  ...row,
})

/** The form for a new entry, or for changing one. Secrets aren't loaded: left empty, they stay. */
export function EntryForm({
  entry,
  tree,
  initialFolder,
  onCancel,
  onSaved,
  onFailed,
}: {
  entry?: Entry
  tree: Tree
  initialFolder: number | null
  onCancel: () => void
  onSaved: (entry: Entry) => void
  onFailed: () => void
}) {
  const [name, setName] = useState(entry?.name ?? '')
  const [shared, setShared] = useState(entry?.shared ?? true)
  const [picked, setPicked] = useState<PickedFolder>(entry || initialFolder === null ? 'untouched' : initialFolder)
  const [description, setDescription] = useState(entry?.description ?? '')
  const [rows, setRows] = useState<Row[]>(() =>
    entry
      ? entry.fields.filter(isSupported).map((field) =>
          newRow({
            id: field.id,
            name: field.name,
            kind: field.kind,
            value: field.value ?? '',
            stored: field.file,
          }),
        )
      : [newRow()],
  )
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const change = (key: number, patch: Partial<Row>) =>
    setRows((rows) => rows.map((row) => (row.key === key ? { ...row, ...patch } : row)))

  const field = async (row: Row): Promise<FieldInput> => {
    const input: FieldInput = { id: row.id, name: row.name.trim(), kind: row.kind }
    if (row.kind === 'file') {
      if (row.file) {
        input.file = { name: row.file.name, type: row.file.type, content: await readBase64(row.file) }
      }
    } else if (row.value !== '' || !row.id) {
      input.value = row.value
    }
    return input
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    setBusy(true)
    setError(null)
    try {
      const body: EntryInput = {
        name: name.trim(),
        shared,
        folder_id: folderToSave(picked, tree),
        description: description.trim(),
        fields: await Promise.all(rows.map(field)),
      }
      const saved = await api<Entry>(entry ? `entries/${entry.id}` : 'entries', {
        method: entry ? 'PUT' : 'POST',
        body,
      })
      onSaved(saved)
    } catch (err) {
      setError(errorMessage(err))
      onFailed()
    } finally {
      setBusy(false)
    }
  }

  return (
    <Card className="entry-editor">
      <CardHeader title={entry ? `Edit ${entry.name}` : 'New secret'} />
      <form
        className="entry-form"
        autoComplete="off"
        {...IGNORED}
        onFocus={keepInView}
        onSubmit={(event) => void submit(event)}
      >
        {error && <Banner title="Couldn't save it">{error}</Banner>}
        <div className="entry-form-row">
          <Field label="Name" hint="Lowercase letters, digits and dashes.">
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
          <Field label="Who sees it">
            <Select value={shared ? 'shared' : 'personal'} onChange={(event) => setShared(event.target.value === 'shared')}>
              <option value="shared">Everyone</option>
              <option value="personal">Only me</option>
            </Select>
          </Field>
        </div>
        <Field label="Folder">
          <Select
            value={chosenFolder(picked, tree, entry?.folder_id ?? null) ?? ''}
            onChange={(event) => setPicked(event.target.value === '' ? null : Number(event.target.value))}
          >
            <option value="">No folder</option>
            {folderChoices(tree).map(({ folder }) => (
              <option key={folder.id} value={folder.id}>
                {folder.path}
              </option>
            ))}
          </Select>
        </Field>
        <Field label="Description" hint="What it's for. It's how it's found.">
          <Textarea
            rows={2}
            value={description}
            onChange={(event) => setDescription(event.target.value)}
            maxLength={1024}
          />
        </Field>

        <div className="entry-form-fields">
          <span className="bx-field-label">Fields</span>
          {rows.map((row) => (
            <div className="field-row" key={row.key}>
              <Input
                mono
                aria-label="Field name"
                value={row.name}
                onChange={(event) => change(row.key, { name: event.target.value })}
                placeholder="password"
                required
                autoComplete="off"
                {...LITERAL}
                {...IGNORED}
              />
              <Select
                aria-label="Kind"
                value={row.kind}
                onChange={(event) => change(row.key, { kind: event.target.value as Kind })}
              >
                <option value="secret">Secret</option>
                <option value="text">Text</option>
                <option value="file">File</option>
              </Select>
              {row.kind === 'file' ? (
                <FilePicker row={row} onChange={(file) => change(row.key, { file })} onError={setError} />
              ) : (
                <div className="field-input">
                  <Textarea
                    rows={1}
                    aria-label="Value"
                    className={row.kind === 'secret' && !row.shown ? 'bx-mono field-masked' : 'bx-mono'}
                    value={row.value}
                    onChange={(event) => change(row.key, { value: event.target.value })}
                    placeholder={row.id && row.kind === 'secret' ? 'Unchanged' : undefined}
                    autoComplete="off"
                    {...LITERAL}
                    {...IGNORED}
                  />
                  {row.kind === 'secret' && (
                    <IconButton
                      size="sm"
                      variant="ghost"
                      label={row.shown ? 'Hide' : 'Show'}
                      icon={row.shown ? <EyeOff /> : <Eye />}
                      onClick={() => change(row.key, { shown: !row.shown })}
                    />
                  )}
                </div>
              )}
              <IconButton
                size="sm"
                variant="ghost"
                label="Remove"
                icon={<X />}
                disabled={rows.length === 1}
                onClick={() => setRows((rows) => rows.filter((other) => other.key !== row.key))}
              />
            </div>
          ))}
          <div>
            <Button size="sm" variant="ghost" icon={<Plus />} onClick={() => setRows((rows) => [...rows, newRow()])}>
              Add field
            </Button>
          </div>
        </div>

        <div className="entry-form-actions">
          <Button variant="ghost" disabled={busy} onClick={onCancel}>
            Cancel
          </Button>
          <Button variant="primary" type="submit" loading={busy}>
            Save
          </Button>
        </div>
      </form>
    </Card>
  )
}

function FilePicker({
  row,
  onChange,
  onError,
}: {
  row: Row
  onChange: (file: File) => void
  onError: (error: string) => void
}) {
  const input = useRef<HTMLInputElement>(null)
  const current = row.file ? { name: row.file.name, size: row.file.size } : row.stored
  return (
    <div className="field-input">
      <Button size="sm" icon={<Paperclip />} onClick={() => input.current?.click()}>
        {current ? 'Replace' : 'Choose file'}
      </Button>
      {current && (
        <span className="field-file">
          {current.name} <span className="field-meta">{formatBytes(current.size)}</span>
        </span>
      )}
      <input
        ref={input}
        type="file"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0]
          event.target.value = ''
          if (!file) return
          if (file.size > MAX_FILE) onError(`${file.name} is larger than 1 MB`)
          else onChange(file)
        }}
      />
    </div>
  )
}
