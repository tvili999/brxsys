import { IconButton, Input, Select, Textarea } from '@brxsys/ui-kit'
import { Eye, EyeOff, X } from '@brxsys/ui-kit/icons'
import { useId } from 'react'
import type { Kind } from '../api'
import { IGNORED, LITERAL } from '../inputs'
import { FilePicker } from './FilePicker'
import { fillFromImage } from './imageFill'
import { keepsValue, KINDS, NO_IMAGE, withKind, type Row } from './row'
import { rowMessage, type RowMessage } from './rowMessage'
import { SetupKeyImage } from './SetupKeyImage'

export function FieldRow({
  row,
  onChange,
  onRemove,
  onError,
}: {
  row: Row
  onChange: (change: (row: Row) => Row) => void
  onRemove?: () => void
  onError: (error: string) => void
}) {
  const messageId = useId()
  const patch = (changed: Partial<Row>) => onChange((row) => ({ ...row, ...changed }))
  const message = rowMessage(row)
  const typedValue = (
    <TypedValue row={row} invalid={message?.kind === 'problem'} messageId={messageId} patch={patch} />
  )
  return (
    <div className="field-row">
      <Input
        mono
        aria-label="Field name"
        value={row.name}
        onChange={(event) => patch({ name: event.target.value })}
        placeholder="password"
        required
        autoComplete="off"
        {...LITERAL}
        {...IGNORED}
      />
      <Select
        aria-label="Kind"
        value={row.kind}
        onChange={(event) => {
          const kind = event.target.value as Kind
          onChange((row) => withKind(row, kind))
        }}
      >
        {KINDS.map(({ kind, label }) => (
          <option key={kind} value={kind}>
            {label}
          </option>
        ))}
      </Select>
      <div className="field-entered" onBlur={() => patch({ wasLeft: true })}>
        {row.kind === 'file' && (
          <FilePicker row={row} onChange={(file) => patch({ file })} onError={onError} />
        )}
        {row.kind === 'totp' && (
          <SetupKeyImage onImage={(file) => void fillFromImage(file, onChange)}>{typedValue}</SetupKeyImage>
        )}
        {(row.kind === 'text' || row.kind === 'secret') && typedValue}
        {message && <Message id={messageId} message={message} />}
      </div>
      <IconButton
        size="sm"
        variant="ghost"
        label="Remove"
        icon={<X />}
        disabled={!onRemove}
        onClick={onRemove}
      />
    </div>
  )
}

function Message({ id, message }: { id: string; message: RowMessage }) {
  if (message.kind === 'problem') {
    return (
      <span id={id} className="bx-field-error" role="alert">
        {message.text}
      </span>
    )
  }
  return (
    <span id={id} className="bx-field-hint field-message" role={message.kind === 'news' ? 'status' : undefined}>
      {message.text}
    </span>
  )
}

function TypedValue({
  row,
  invalid,
  messageId,
  patch,
}: {
  row: Row
  invalid: boolean
  messageId: string
  patch: (changed: Partial<Row>) => void
}) {
  const isCode = row.kind === 'totp'
  const canHide = row.kind !== 'text'
  const mask = canHide && !row.shown ? 'field-masked' : ''
  const typed = {
    'aria-describedby': messageId,
    'aria-invalid': invalid || undefined,
    value: row.value,
    autoComplete: 'off',
    ...LITERAL,
    ...IGNORED,
  }
  const unchanged = canHide && keepsValue(row) ? 'Unchanged' : undefined
  return (
    <div className="field-input">
      {isCode ? (
        <Input
          {...typed}
          mono
          invalid={invalid}
          aria-label="Setup key or link"
          className={mask}
          shellClassName="field-setup-key"
          onChange={(event) => patch({ value: event.target.value, image: NO_IMAGE })}
          placeholder={unchanged ?? 'Setup key or otpauth:// link'}
        />
      ) : (
        <Textarea
          {...typed}
          rows={1}
          aria-label="Value"
          className={`bx-mono ${mask}`}
          onChange={(event) => patch({ value: event.target.value })}
          placeholder={unchanged}
        />
      )}
      {canHide && (
        <IconButton
          size="sm"
          variant="ghost"
          label={row.shown ? 'Hide' : 'Show'}
          icon={row.shown ? <EyeOff /> : <Eye />}
          onClick={() => patch({ shown: !row.shown })}
        />
      )}
    </div>
  )
}
