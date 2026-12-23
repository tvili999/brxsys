import { Button, Field, Input } from '@brxsys/ui-kit'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { errorMessage } from '../api'
import { IGNORED, LITERAL } from '../inputs'
import { nameProblem } from '../names'

/** Asks for an ordinary entry's name. */
export function NameForm({
  initial = '',
  initialError = null,
  hint,
  action,
  onName,
  onCancel,
}: {
  initial?: string
  initialError?: string | null
  hint: string
  /** What the button says. */
  action: string
  /** Hears a well-formed name, and closes the modal. What it rejects with shows under the name. */
  onName: (name: string) => Promise<void>
  onCancel: () => void
}) {
  const [name, setName] = useState(initial)
  const [error, setError] = useState(initialError)
  const [busy, setBusy] = useState(false)
  /** Set at once, unlike the state: a double click comes before the next render. */
  const running = useRef(false)
  const input = useRef<HTMLInputElement>(null)

  useEffect(() => {
    input.current?.focus()
    input.current?.select()
  }, [])

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (running.current) return
    const trimmed = name.trim()
    const problem = nameProblem(trimmed)
    setError(problem)
    if (problem !== null) return input.current?.focus()
    running.current = true
    setBusy(true)
    try {
      // It stays busy when this works: the modal is closing.
      await onName(trimmed)
    } catch (err) {
      setError(errorMessage(err))
      setBusy(false)
      running.current = false
      input.current?.focus()
    }
  }

  return (
    <form className="modal-form" autoComplete="off" noValidate {...IGNORED} onSubmit={(event) => void submit(event)}>
      <Field label="Name" hint={hint} error={error}>
        <Input
          ref={input}
          mono
          value={name}
          invalid={error !== null}
          aria-invalid={error !== null || undefined}
          readOnly={busy}
          onChange={(event) => {
            setName(event.target.value)
            setError(null)
          }}
          placeholder="gitlab-login"
          autoComplete="off"
          {...LITERAL}
          {...IGNORED}
        />
      </Field>
      <div className="modal-actions">
        <Button variant="ghost" disabled={busy} onClick={onCancel}>
          Cancel
        </Button>
        <Button variant="primary" type="submit" loading={busy}>
          {action}
        </Button>
      </div>
    </form>
  )
}
