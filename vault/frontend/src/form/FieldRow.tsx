import { IconButton, Input, Select, Textarea } from '@brxsys/ui-kit'
import { Eye, EyeOff, X } from '@brxsys/ui-kit/icons'
import { useId } from 'react'
import type { FormKind } from '../api'
import { IGNORED, LITERAL } from '../inputs'
import { FilePicker } from './FilePicker'
import { keepsValue, needsNewValue, NEEDS_NEW_VALUE, rowProblem, withKind, type KindOption, type Row } from './row'

export function FieldRow({
  row,
  kinds,
  onChange,
  onRemove,
  onError,
}: {
  row: Row
  kinds: KindOption[]
  onChange: (change: (row: Row) => Row) => void
  onRemove?: () => void
  onError: (error: string) => void
}) {
  const messageId = useId()
  const patch = (changed: Partial<Row>) => onChange((row) => ({ ...row, ...changed }))
  const problem = row.wasLeft ? rowProblem(row) : null
  const hint = needsNewValue(row) ? NEEDS_NEW_VALUE : null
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
          const kind = event.target.value as FormKind
          onChange((row) => withKind(row, kind))
        }}
      >
        {kinds.map(({ kind, label }) => (
          <option key={kind} value={kind}>
            {label}
          </option>
        ))}
      </Select>
      <div className="field-entered" onBlur={() => patch({ wasLeft: true })}>
        {row.kind === 'file' ? (
          <FilePicker row={row} onChange={(file) => patch({ file })} onError={onError} />
        ) : (
          <TypedValue row={row} invalid={problem !== null} messageId={messageId} patch={patch} />
        )}
        {problem ? (
          <span id={messageId} className="bx-field-error" role="alert">
            {problem}
          </span>
        ) : (
          hint && (
            <span id={messageId} className="bx-field-hint">
              {hint}
            </span>
          )
        )}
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
          onChange={(event) => patch({ value: event.target.value })}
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
