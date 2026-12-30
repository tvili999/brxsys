import { cx, formatBytes, IconButton } from '@brxsys/ui-kit'
import { Check, Copy, Download, Eye, EyeOff } from '@brxsys/ui-kit/icons'
import type { UiDisplay } from '@brxsys/client'
import type { Field } from '../api'
import { UNSUPPORTED } from '../unsupported'
import { ShownCode } from './ShownCode'
import { useField } from './useField'

/** A field's value with its buttons: on one line in a sentence (`inline`), or in full in a block. */
export function ShownField({
  path,
  field,
  of,
  display,
  onGone,
}: {
  path: string
  field: Field
  /** What its entry is called, for the buttons' names where nothing around them says it. */
  of?: string
  display: UiDisplay
  onGone: () => void
}) {
  const { shown, busy, copied, error, toggle, copy, download } = useField(path, field, onGone)
  const inline = display === 'inline'
  const name = of ? `${field.name} of ${of}` : field.name
  if (field.kind === 'unknown') return <UnsupportedField name={field.name} display={display} />
  if (field.kind === 'totp') {
    return <ShownCode path={path} fieldId={field.id} name={name} display={display} onGone={onGone} />
  }
  const button = { size: 'sm', variant: 'ghost', 'aria-disabled': busy } as const

  return (
    <span className={cx('show-field', inline && 'show-field--inline')}>
      {/* In a sentence there's room for one of them; the next action brings the value back. */}
      {(!inline || error === null) &&
        (field.kind === 'file' ? (
          <span className="show-value">
            {field.file?.name} <span className="show-quiet">{formatBytes(field.file?.size ?? 0)}</span>
          </span>
        ) : shown === null ? (
          <span className="show-value show-value--hidden" aria-hidden>
            ••••••••
          </span>
        ) : shown === '' ? (
          <span className="show-value show-quiet">(empty)</span>
        ) : (
          <span className="show-value bx-mono">{inline ? shown.replace(/\r\n|\r|\n/g, '⏎') : shown}</span>
        ))}
      {error !== null && (
        <span className="show-value show-error" role="alert">
          {error}
        </span>
      )}
      <span className="show-buttons">
        {field.kind === 'secret' && (
          <IconButton
            {...button}
            label={`${shown === null ? 'Reveal' : 'Hide'} ${name}`}
            icon={shown === null ? <Eye /> : <EyeOff />}
            onClick={toggle}
          />
        )}
        {field.kind === 'file' ? (
          <IconButton {...button} label={`Download ${name}`} icon={<Download />} onClick={download} />
        ) : (
          <IconButton
            {...button}
            label={`Copy ${name}`}
            icon={copied ? <Check /> : <Copy />}
            onClick={copy}
          />
        )}
      </span>
      <span className="bx-visually-hidden" role="status">
        {copied ? 'Copied' : ''}
      </span>
    </span>
  )
}

function UnsupportedField({ name, display }: { name: string; display: UiDisplay }) {
  return (
    <span className={cx('show-field', display === 'inline' && 'show-field--inline show-field--no-buttons')} title={name}>
      <span className="show-value show-quiet">{UNSUPPORTED}</span>
    </span>
  )
}
