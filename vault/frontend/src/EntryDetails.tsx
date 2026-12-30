import {
  Banner,
  Button,
  Card,
  CardHeader,
  DescriptionList,
  formatBytes,
  IconButton,
  Modal,
} from '@brxsys/ui-kit'
import { ArrowLeft, Check, Copy, Download, Eye, EyeOff, Folder, Info, Pencil, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useMemo, useState } from 'react'
import { api, downloadFile, errorMessage, fieldValue, oneTimeCode, setupKey, type Entry, type Field } from './api'
import { copyValue } from './clipboard'
import { ScopePill } from './ScopePill'
import { OneTimeCode } from './totp/OneTimeCode'
import { cannotBeSaved, UNSUPPORTED, whyNot } from './unsupported'

/** An entry: its fields, with secrets hidden until revealed. */
export function EntryDetails({
  entry,
  folderPath,
  onBack,
  onEdit,
  onDeleted,
  onGone,
}: {
  entry: Entry
  folderPath?: string
  onBack: () => void
  onEdit: () => void
  onDeleted: () => void
  onGone: () => void
}) {
  const [error, setError] = useState<string | null>(null)
  const [deleting, setDeleting] = useState(false)
  const [busy, setBusy] = useState(false)

  const isLocked = cannotBeSaved(entry)

  const showError = (err: unknown) => setError(err === null ? null : errorMessage(err))

  const remove = async () => {
    setBusy(true)
    try {
      await api(`entries/${entry.id}`, { method: 'DELETE' })
      onDeleted()
    } catch (err) {
      setError(errorMessage(err))
      setDeleting(false)
    } finally {
      setBusy(false)
    }
  }

  return (
    <Card className="entry-details">
      <CardHeader
        title={
          <span className="entry-title">
            <IconButton size="sm" variant="ghost" label="Back" icon={<ArrowLeft />} onClick={onBack} />
            <span className="entry-name bx-mono">{entry.name}</span>
            <ScopePill entry={entry} />
          </span>
        }
        description={entry.description || undefined}
        actions={
          <div className="entry-actions">
            <Button size="sm" variant="soft-danger" icon={<Trash2 />} onClick={() => setDeleting(true)}>
              Delete
            </Button>
            <Button size="sm" icon={<Pencil />} disabled={isLocked} onClick={onEdit}>
              Edit
            </Button>
          </div>
        }
      />
      {folderPath && (
        <p className="entry-folder">
          <Folder aria-hidden />
          <span aria-label={`Folder: ${folderPath}`}>{folderPath}</span>
        </p>
      )}
      {entry.overridden && (
        <Banner tone="neutral" icon={<Info />} title="Your personal entry of this name is used instead" />
      )}
      {isLocked && <Banner tone="neutral" icon={<Info />} title={whyNot('edited')} />}
      {error && <Banner title="Something went wrong">{error}</Banner>}
      <DescriptionList
        className="entry-field-list"
        items={entry.fields.map((field) => ({
          label: field.name,
          value: <FieldValue path={`entries/${entry.id}`} field={field} onError={showError} onGone={onGone} />,
        }))}
      />
      <Modal
        open={deleting}
        onClose={() => !busy && setDeleting(false)}
        icon={<Trash2 />}
        tone="rose"
        title={`Delete ${entry.name}?`}
        description="Its values are gone for good."
        actions={
          <>
            <Button variant="ghost" disabled={busy} onClick={() => setDeleting(false)}>
              Cancel
            </Button>
            <Button variant="danger" loading={busy} onClick={() => void remove()}>
              Delete
            </Button>
          </>
        }
      />
    </Card>
  )
}

/** A field's value with its buttons; `path` is its entry's in the API, e.g. `entries/<id>`. `onError` gets what
 * went wrong, and null when the next action starts. */
export function FieldValue({
  path,
  field,
  onError,
  onGone,
}: {
  path: string
  field: Field
  onError: (error: unknown) => void
  onGone?: () => void
}) {
  const [revealed, setRevealed] = useState<string | null>(null)
  const [copied, setCopied] = useState(false)

  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(false), 1500)
    return () => window.clearTimeout(timer)
  }, [copied])

  const run = (action: () => Promise<void>) => () => {
    onError(null)
    void action().catch(onError)
  }
  const value = async () => field.value ?? revealed ?? (await fieldValue(path, field))

  if (field.kind === 'unknown') return <span className="field-unsupported">{UNSUPPORTED}</span>
  if (field.kind === 'totp') return <SavedCode path={path} fieldId={field.id} onGone={onGone} />

  if (field.kind === 'file') {
    return (
      <span className="field-value">
        <span className="field-file">
          {field.file?.name} <span className="field-meta">{formatBytes(field.file?.size ?? 0)}</span>
        </span>
        <IconButton
          size="sm"
          variant="ghost"
          label="Download"
          icon={<Download />}
          onClick={run(() => downloadFile(path, field))}
        />
      </span>
    )
  }

  const shown = field.kind === 'text' ? (field.value ?? '') : revealed
  return (
    <span className="field-value">
      <span className={shown === null ? 'field-text field-text--hidden' : 'field-text bx-mono'}>
        {shown ?? '••••••••'}
      </span>
      {field.kind === 'secret' && (
        <IconButton
          size="sm"
          variant="ghost"
          label={revealed === null ? 'Show' : 'Hide'}
          icon={revealed === null ? <Eye /> : <EyeOff />}
          onClick={run(async () => setRevealed(revealed === null ? await value() : null))}
        />
      )}
      <IconButton
        size="sm"
        variant="ghost"
        label="Copy"
        icon={copied ? <Check /> : <Copy />}
        // copyValue starts the copy before anything is awaited, for iOS (see clipboard.ts).
        onClick={run(async () => {
          if (await copyValue(field.value ?? revealed ?? fieldValue(path, field))) setCopied(true)
          else onError("Couldn't copy it: the browser didn't allow it")
        })}
      />
    </span>
  )
}

function SavedCode({ path, fieldId, onGone }: { path: string; fieldId: string; onGone?: () => void }) {
  const source = useMemo(
    () => ({ code: () => oneTimeCode(path, fieldId), setupKey: () => setupKey(path, fieldId) }),
    [path, fieldId],
  )
  return <OneTimeCode source={source} onGone={onGone} />
}
