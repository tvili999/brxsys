import {
  Banner,
  Button,
  Card,
  CardHeader,
  Field,
  Input,
  Select,
  Textarea,
} from '@brxsys/ui-kit'
import { Plus } from '@brxsys/ui-kit/icons'
import { useRef, useState, type FocusEvent, type FormEvent } from 'react'
import { api, errorMessage, readBase64, type Entry, type EntryInput } from './api'
import { chosenFolder, folderToSave, type PickedFolder } from './folders/picked'
import { folderChoices, type Tree } from './folders/tree'
import { FieldRow } from './form/FieldRow'
import { fieldInput, newRow, rowProblem, savedRow, type Row } from './form/row'
import { IGNORED, LITERAL } from './inputs'
import { isSupported } from './unsupported'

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

function focusEntered(fieldList: HTMLElement | null, index: number) {
  const entered = fieldList?.querySelectorAll('.field-entered')[index]
  entered?.querySelector<HTMLElement>('input:not([hidden]), textarea, button')?.focus()
}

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
    entry ? entry.fields.filter(isSupported).map((field) => savedRow(field.name, field)) : [newRow()],
  )
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const fieldList = useRef<HTMLDivElement>(null)

  const updateRow = (key: number, change: (row: Row) => Row) =>
    setRows((rows) => rows.map((row) => (row.key === key ? change(row) : row)))

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    const firstProblem = rows.findIndex((row) => rowProblem(row) !== null)
    if (firstProblem !== -1) {
      setRows((rows) => rows.map((row) => ({ ...row, wasLeft: true })))
      focusEntered(fieldList.current, firstProblem)
      return
    }
    setBusy(true)
    setError(null)
    try {
      const body: EntryInput = {
        name: name.trim(),
        shared,
        folder_id: folderToSave(picked, tree),
        description: description.trim(),
        fields: await Promise.all(rows.map((row) => fieldInput(row, readBase64))),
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

        <div className="entry-form-fields" ref={fieldList}>
          <span className="bx-field-label">Fields</span>
          {rows.map((row) => (
            <FieldRow
              key={row.key}
              row={row}
              onChange={(change) => updateRow(row.key, change)}
              onRemove={rows.length > 1 ? () => setRows((rows) => rows.filter(({ key }) => key !== row.key)) : undefined}
              onError={setError}
            />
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
