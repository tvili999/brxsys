import { Check, ChevronDown, Copy } from 'lucide-react'
import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react'
import { copyText } from '../clipboard'
import { cx } from '../cx'

export type FieldProps = Omit<ComponentProps<'label'>, 'children'> & {
  label: ReactNode
  hint?: ReactNode
  /** Shown instead of the hint. Pass `invalid` to the control as well. */
  error?: ReactNode
  children: ReactNode
}

/** Label above a control, with an optional hint or error below. Wrapping in <label> links the two. */
export function Field({ label, hint, error, className, children, ...props }: FieldProps) {
  return (
    <label className={cx('bx-field', className)} {...props}>
      <span className="bx-field-label">{label}</span>
      {children}
      {error ? (
        <span className="bx-field-error" role="alert">
          {error}
        </span>
      ) : (
        hint && <span className="bx-field-hint">{hint}</span>
      )}
    </label>
  )
}

export type InputProps = ComponentProps<'input'> & {
  /** Leading icon, e.g. `<Search />`. */
  icon?: ReactNode
  /** Content at the right edge, inside the field. */
  trailing?: ReactNode
  /** Monospace text, for URLs, tokens and routes. */
  mono?: boolean
  invalid?: boolean
  /** `raised` sits on the page background (white with a shadow) instead of inside a card. */
  variant?: 'filled' | 'raised'
  /** Class for the outer shell; `className` goes to the <input>. */
  shellClassName?: string
}

export function Input({
  icon,
  trailing,
  mono = false,
  invalid = false,
  variant = 'filled',
  shellClassName,
  className,
  disabled,
  ...props
}: InputProps) {
  return (
    <div
      className={cx(
        'bx-input',
        mono && 'bx-input--mono',
        variant === 'raised' && 'bx-input--raised',
        invalid && 'bx-input--invalid',
        disabled && 'bx-input--disabled',
        shellClassName,
      )}
    >
      {icon}
      <input
        className={cx('bx-input-control', className)}
        disabled={disabled}
        aria-invalid={invalid || undefined}
        {...props}
      />
      {trailing && <span className="bx-input-trailing">{trailing}</span>}
    </div>
  )
}

/** Masks the middle of a secret, keeping the prefix (e.g. `bxp_`) and the last few characters. */
export function maskSecret(value: string, { keepStart = 4, keepEnd = 4, dots = 10 } = {}) {
  if (value.length <= keepStart + keepEnd) return value
  return `${value.slice(0, keepStart)}${'•'.repeat(dots)}${value.slice(-keepEnd)}`
}

export type CopyFieldProps = {
  value: string
  /** Show the value masked (see `maskSecret`). Copying always copies the real value. */
  masked?: boolean
  copyLabel?: string
  onCopied?: () => void
  className?: string
}

/** A read-only monospace value with a copy button, for tokens and generated URLs. */
export function CopyField({ value, masked = false, copyLabel = 'Copy', onCopied, className }: CopyFieldProps) {
  const [copied, setCopied] = useState(false)

  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(false), 1500)
    return () => window.clearTimeout(timer)
  }, [copied])

  const onCopy = async () => {
    if (await copyText(value)) {
      setCopied(true)
      onCopied?.()
    }
  }

  return (
    <Input
      mono
      readOnly
      value={masked ? maskSecret(value) : value}
      shellClassName={className}
      onFocus={(event) => !masked && event.currentTarget.select()}
      trailing={
        <button type="button" className="bx-input-copy" aria-label={copyLabel} title={copyLabel} onClick={onCopy}>
          {copied ? <Check /> : <Copy />}
        </button>
      }
    />
  )
}

export type SelectProps = ComponentProps<'select'> & { shellClassName?: string }

export function Select({ shellClassName, ...props }: SelectProps) {
  return (
    <div className={cx('bx-select', shellClassName)}>
      <select {...props} />
      <ChevronDown aria-hidden />
    </div>
  )
}

export function Textarea({ className, ...props }: ComponentProps<'textarea'>) {
  return <textarea className={cx('bx-textarea', className)} {...props} />
}

type CheckRowProps = Omit<ComponentProps<'input'>, 'type'> & {
  /** Bold text next to the control. */
  label?: ReactNode
  /** Secondary line under the label. */
  description?: ReactNode
}

function CheckRow({
  control,
  label,
  description,
  className,
  disabled,
  ...props
}: CheckRowProps & { control: 'toggle' | 'checkbox' | 'radio' }) {
  const input = (
    <input
      type={control === 'radio' ? 'radio' : 'checkbox'}
      role={control === 'toggle' ? 'switch' : undefined}
      className={cx(`bx-${control}`, !label && !description && className)}
      disabled={disabled}
      {...props}
    />
  )
  if (!label && !description) return input

  return (
    <label className={cx('bx-check-row', disabled && 'bx-check-row--disabled', className)}>
      {input}
      <span className="bx-check-row-text">
        {label && <span className="bx-check-row-title">{label}</span>}
        {description && <span className="bx-check-row-description">{description}</span>}
      </span>
    </label>
  )
}

export type ToggleProps = CheckRowProps

/** On/off switch; a native checkbox underneath, so `checked` and `onChange` work as usual. */
export function Toggle(props: ToggleProps) {
  return <CheckRow control="toggle" {...props} />
}

export type CheckboxProps = CheckRowProps

export function Checkbox(props: CheckboxProps) {
  return <CheckRow control="checkbox" {...props} />
}

export type RadioProps = CheckRowProps

/** One option of a choice. Those with the same `name` belong together, also for the arrow keys. */
export function Radio(props: RadioProps) {
  return <CheckRow control="radio" {...props} />
}

export type SliderProps = Omit<ComponentProps<'input'>, 'type' | 'children'> & {
  /** Bold text above the slider. */
  label?: ReactNode
  /** Secondary line under the label. */
  description?: ReactNode
  /** Show the value above the slider's right end. */
  showValue?: boolean
  /** How the value is shown and read out, e.g. `(value) => `${value} GB``. */
  formatValue?: (value: number) => string
}

/** A number picked by dragging; a native range input underneath, so `value`, `min`, `step` etc. work as usual. */
export function Slider({
  label,
  description,
  showValue = false,
  formatValue = String,
  className,
  disabled,
  onChange,
  ref,
  ...props
}: SliderProps) {
  const input = useRef<HTMLInputElement>(null)
  useImperativeHandle(ref, () => input.current!)
  const [current, setCurrent] = useState(Number(props.value ?? props.defaultValue ?? 0))
  // The browser clamps the value, rounds it to a step and has its own default, so ask it.
  useLayoutEffect(() => setCurrent(input.current!.valueAsNumber))
  // Resetting the form changes the value without a change event, and only after the reset event.
  useEffect(() => {
    const form = input.current!.form
    const onReset = () => setTimeout(() => input.current && setCurrent(input.current.valueAsNumber))
    form?.addEventListener('reset', onReset)
    return () => form?.removeEventListener('reset', onReset)
  }, [props.form])

  const wrapped = Boolean(label || description || showValue)
  const text = formatValue(current)
  const control = (
    <input
      ref={input}
      type="range"
      className={cx('bx-slider', !wrapped && className)}
      disabled={disabled}
      aria-valuetext={text === String(current) ? undefined : text}
      onChange={(event) => {
        setCurrent(event.currentTarget.valueAsNumber)
        onChange?.(event)
      }}
      {...props}
    />
  )
  if (!wrapped) return control

  // Without a text of its own it isn't a label, so it can go into a Field, which is one.
  const Wrapper = label || description ? 'label' : 'span'
  return (
    <Wrapper className={cx('bx-slider-field', disabled && 'bx-slider-field--disabled', className)}>
      {(label || showValue) && (
        <span className="bx-slider-head">
          {label && <span className="bx-check-row-title">{label}</span>}
          {showValue && (
            <span className="bx-slider-value" aria-hidden>
              {text}
            </span>
          )}
        </span>
      )}
      {description && <span className="bx-check-row-description">{description}</span>}
      {control}
    </Wrapper>
  )
}
