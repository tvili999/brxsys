import type { ReactNode } from 'react'

type SwitchProps<T extends string> = { label: string; value: T; options: { value: T; label: ReactNode }[]; onChange: (value: T) => void }

/** A choice of a few, all of them in sight. */
export function Switch<T extends string>({ label, value, options, onChange }: SwitchProps<T>) {
  return (
    <div className="switch" role="group" aria-label={label}>
      {options.map((option) => (
        <button key={option.value} type="button" className="switch-option" aria-pressed={option.value === value} onClick={() => onChange(option.value)}>
          {option.label}
        </button>
      ))}
    </div>
  )
}
