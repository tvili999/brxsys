import { Button, formatBytes, IconButton, Input, Select, Textarea } from '@brxsys/ui-kit'
import { Eye, EyeOff, Paperclip, X } from '@brxsys/ui-kit/icons'
import { useId, useRef, useState } from 'react'
import { MAX_FILE } from '../api'
import { IGNORED, LITERAL } from '../inputs'
import type { Entered } from './fieldProblem'
import type { AskedField } from './params'

/**
 * A field of the form, by its type. A secret isn't a password input, which browsers offer to save:
 * it's text drawn as dots (`field-masked`).
 */
export function RequestField({
  field,
  entered,
  error,
  onChange,
  onError,
}: {
  field: AskedField
  entered: Entered
  error?: string
  onChange: (patch: Partial<Entered>) => void
  onError: (error: string) => void
}) {
  const id = useId()
  const [shown, setShown] = useState(false)
  const picker = useRef<HTMLInputElement>(null)
  const optional = field.required === false
  const label = field.label ?? field.name
  const hidden = ['secret', 'long_text', 'totp'].includes(field.type) && !shown
  const invalid = error !== undefined
  const control = {
    id,
    'aria-describedby': `${id}-help ${id}-error`,
    'aria-invalid': invalid || undefined,
  }
  const typed = {
    ...control,
    'aria-required': !optional,
    value: entered.value,
    className: hidden ? 'field-masked' : undefined,
    autoComplete: 'off',
    ...LITERAL,
    ...IGNORED,
  }
  const reveal = (
    <IconButton
      size="sm"
      variant="ghost"
      label={`${shown ? 'Hide' : 'Show'} ${label}`}
      icon={shown ? <EyeOff /> : <Eye />}
      onClick={() => setShown(!shown)}
    />
  )

  const input = () => {
    switch (field.type) {
      case 'text':
        return <Input {...typed} invalid={invalid} onChange={(event) => onChange({ value: event.target.value })} />
      case 'secret':
      case 'totp':
        return (
          <div className="field-input">
            <Input
              {...typed}
              mono
              invalid={invalid}
              placeholder={field.type === 'totp' ? 'Setup key or otpauth:// link' : undefined}
              onChange={(event) => onChange({ value: event.target.value })}
            />
            {reveal}
          </div>
        )
      case 'long_text':
        return (
          <div className="field-input">
            <Textarea
              {...typed}
              className={hidden ? 'bx-mono field-masked' : 'bx-mono'}
              rows={4}
              onChange={(event) => onChange({ value: event.target.value })}
            />
            {reveal}
          </div>
        )
      case 'choice':
        return (
          <Select
            {...control}
            aria-required={!optional}
            value={entered.value}
            onChange={(event) => onChange({ value: event.target.value })}
          >
            {/* Nothing is chosen for the user, and what's optional can be left out again. */}
            {(optional || !field.default) && <option value="">{optional ? 'None' : 'Choose one'}</option>}
            {field.options?.map((option) => (
              <option key={option} value={option}>
                {option}
              </option>
            ))}
          </Select>
        )
      case 'file':
        return (
          <div className="field-input">
            <Button
              {...control}
              aria-label={`${entered.file ? 'Replace' : 'Choose'} ${label}`}
              size="sm"
              icon={<Paperclip />}
              onClick={() => picker.current?.click()}
            >
              {entered.file ? 'Replace' : 'Choose file'}
            </Button>
            {entered.file && (
              <>
                <span className="field-file">
                  {entered.file.name} <span className="field-meta">{formatBytes(entered.file.size)}</span>
                </span>
                <IconButton
                  size="sm"
                  variant="ghost"
                  label={`Remove ${label}`}
                  icon={<X />}
                  onClick={() => onChange({ file: null })}
                />
              </>
            )}
            <input
              ref={picker}
              type="file"
              hidden
              onChange={(event) => {
                const file = event.target.files?.[0]
                event.target.value = ''
                if (!file) return
                if (file.size > MAX_FILE) onError(`${file.name} is larger than 1 MB`)
                else if (file.size === 0) onError(`${file.name} is empty`)
                else onChange({ file })
              }}
            />
          </div>
        )
    }
  }

  return (
    <div className="request-field">
      <label className="bx-field-label" htmlFor={id}>
        {label}
        {optional && ' (optional)'}
      </label>
      {input()}
      {invalid && (
        <span className="bx-field-error" id={`${id}-error`} role="alert">
          {error}
        </span>
      )}
      {field.help && (
        <span className="bx-field-hint" id={`${id}-help`}>
          {field.help}
        </span>
      )}
    </div>
  )
}
