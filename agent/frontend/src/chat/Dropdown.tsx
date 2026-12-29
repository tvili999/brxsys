import { cx } from '@brxsys/ui-kit'
import { Check, ChevronDown } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type ReactNode } from 'react'

export type DropdownOption<T extends string> = {
  value: T
  label: ReactNode
  /** Shown after the label, e.g. a badge. */
  extra?: ReactNode
  /** A tooltip for the option, e.g. what a model is good for. */
  title?: string
}

export type DropdownProps<T extends string> = {
  /** What it sets, e.g. "Model"; shown muted before the value, and as the popover's heading. */
  label: string
  /** What it does, in a sentence or two, above the options. */
  description?: string
  value: T
  options: DropdownOption<T>[]
  onChange: (value: T) => void
}

/** A button showing the current value, opening a list of options above it. */
export function Dropdown<T extends string>({ label, description, value, options, onChange }: DropdownProps<T>) {
  const [open, setOpen] = useState(false)
  const root = useRef<HTMLDivElement>(null)

  // Clicking outside or pressing Escape closes it.
  useEffect(() => {
    if (!open) return
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false)
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false)
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
    }
  }, [open])

  const current = options.find((option) => option.value === value)

  return (
    <div className="dropdown" ref={root}>
      <button
        type="button"
        className={cx('dropdown-button', open && 'dropdown-button--open')}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <span className="dropdown-label">{label}</span>
        <span className="dropdown-value">{current?.label ?? value}</span>
        <ChevronDown aria-hidden />
      </button>
      {open && (
        <div className="dropdown-popover">
          <h3 className="dropdown-heading">{label}</h3>
          {description && <p className="dropdown-description">{description}</p>}
          <ul role="listbox" aria-label={label}>
            {options.map((option) => (
              <li key={option.value}>
                <button
                  type="button"
                  role="option"
                  className="dropdown-option"
                  title={option.title}
                  aria-selected={option.value === value}
                  onClick={() => {
                    setOpen(false)
                    if (option.value !== value) onChange(option.value)
                  }}
                >
                  <span className="dropdown-option-label">{option.label}</span>
                  {option.extra}
                  {option.value === value && <Check aria-hidden />}
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  )
}
