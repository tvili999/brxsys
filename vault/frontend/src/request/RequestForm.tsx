import { Banner, Button } from '@brxsys/ui-kit'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { api, ApiError, errorMessage, readBase64, type SavedRequest } from '../api'
import { IGNORED } from '../inputs'
import { openPage, type ModalPages } from '../modal/open'
import type { AskedField, Params } from './params'
import { RequestField, type Entered } from './RequestField'

/** How long an entry stays that isn't saved under a name, in seconds. */
const KEPT_FOR = 24 * 3600

const isEmpty = ({ value, file }: Entered) => !file && !value.trim()

/**
 * The form itself. What was typed stays through every error; it's gone once it's saved. It's saved
 * for a while, or permanently under a name, which a modal asks for: that never gets the values.
 */
export function RequestForm({
  params,
  onSaved,
  onDecline,
}: {
  params: Params
  onSaved: (saved: SavedRequest) => void
  /** Rejects when the chat doesn't take it. */
  onDecline: () => Promise<void>
}) {
  const [entered, setEntered] = useState<Record<string, Entered>>(() =>
    Object.fromEntries(params.fields.map((field) => [field.name, { value: field.default ?? '', file: null }])),
  )
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [failed, setFailed] = useState<{ title: string; message: string } | null>(null)
  const [busy, setBusy] = useState<'submit' | 'save' | 'decline' | null>(null)
  /** Set at once, unlike the state: a double click comes before the next render. */
  const running = useRef(false)
  const form = useRef<HTMLFormElement>(null)
  const saveButton = useRef<HTMLButtonElement>(null)
  /** What's in the fields now, for what goes on after the modal. */
  const latest = useRef(entered)
  useEffect(() => {
    latest.current = entered
  })
  const toFirstError = useRef(false)

  // Once the errors are rendered: before, nothing is marked as invalid yet.
  useEffect(() => {
    if (!toFirstError.current) return
    toFirstError.current = false
    form.current?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus()
  }, [errors])

  const clearError = (key: string) =>
    setErrors((errors) => Object.fromEntries(Object.entries(errors).filter(([other]) => other !== key)))

  const change = (field: AskedField, patch: Partial<Entered>) => {
    setEntered((entered) => ({ ...entered, [field.name]: { ...entered[field.name], ...patch } }))
    clearError(field.name)
  }

  const showErrors = (errors: Record<string, string>) => {
    toFirstError.current = true
    setErrors(errors)
  }

  /** Whether all that's required is there; otherwise it says what isn't. */
  const isFilled = () => {
    const wrong: Record<string, string> = {}
    for (const field of params.fields) {
      if (field.required !== false && isEmpty(latest.current[field.name])) {
        wrong[field.name] = field.type === 'file' ? 'Choose a file' : 'Fill this in'
      }
    }
    if (Object.keys(wrong).length > 0) {
      showErrors(wrong)
      return false
    }
    setErrors({})
    return true
  }

  const run = async (title: string, action: () => Promise<void>) => {
    if (running.current) return
    running.current = true
    setFailed(null)
    try {
      await action()
    } catch (err) {
      setFailed({ title, message: errorMessage(err) })
    } finally {
      running.current = false
      setBusy(null)
    }
  }

  const store = async (keep: { temporary: { expires_in: number } } | { permanent: { name: string } }) => {
    const entered = latest.current
    const values = await Promise.all(
      params.fields
        .filter((field) => !isEmpty(entered[field.name]))
        .map(async ({ name }) => {
          const { value, file } = entered[name]
          if (!file) return { name, value }
          return { name, file: { name: file.name, type: file.type, content: await readBase64(file) } }
        }),
    )
    onSaved(await api<SavedRequest>('request', { method: 'POST', body: { params, values, keep } }))
  }

  const submit = () =>
    void run('Couldn’t save it', async () => {
      if (!isFilled()) return
      setBusy('submit')
      await store({ temporary: { expires_in: KEPT_FOR } })
    })

  const save = () =>
    void run('Couldn’t save it', async () => {
      if (!isFilled()) return
      let ask: ModalPages['name']['data'] = { name: params.name ?? '' }
      for (;;) {
        // No button is disabled while the modal is open: this one gets the focus back.
        const answer = await openPage('name', ask, saveButton.current)
        if (!answer || !isFilled()) return
        setBusy('save')
        try {
          return await store({ permanent: { name: answer.name } })
        } catch (err) {
          if (!(err instanceof ApiError && err.status === 409)) throw err
          // Taken since the modal checked it.
          ask = { name: answer.name, taken: true }
          setBusy(null)
        }
      }
    })

  const permanent = params.keep === 'permanent'
  const onSubmit = (event: FormEvent) => {
    event.preventDefault()
    if (permanent) save()
    else submit()
  }

  return (
    <form
      ref={form}
      className="request-form"
      aria-label={params.title}
      autoComplete="off"
      noValidate
      {...IGNORED}
      onSubmit={onSubmit}
    >
      <div className="show-header">
        <span className="show-title">{params.title}</span>
        {params.reason && <span className="request-reason">{params.reason}</span>}
        <span className="show-quiet">
          The agent asked for this. What you enter is stored in the vault for 24 hours unless you save it, and not
          sent in the chat.
        </span>
      </div>

      {params.fields.map((field) => (
        <RequestField
          key={field.name}
          field={field}
          entered={entered[field.name]}
          error={errors[field.name]}
          onChange={(patch) => change(field, patch)}
          onError={(error) => setErrors((errors) => ({ ...errors, [field.name]: error }))}
        />
      ))}

      {failed && <Banner title={failed.title}>{failed.message}</Banner>}
      <div className="show-actions">
        {/* The primary one is the form's submit button, so Enter in a field does the same. */}
        <Button
          variant={permanent ? 'default' : 'primary'}
          type={permanent ? 'button' : 'submit'}
          loading={busy === 'submit'}
          disabled={busy !== null}
          onClick={permanent ? submit : undefined}
        >
          Submit
        </Button>
        <Button
          variant="ghost"
          loading={busy === 'decline'}
          disabled={busy !== null}
          onClick={() =>
            void run('Couldn’t decline', () => {
              setBusy('decline')
              return onDecline()
            })
          }
        >
          Decline
        </Button>
        <Button
          ref={saveButton}
          className="request-save"
          variant={permanent ? 'primary' : 'default'}
          type={permanent ? 'submit' : 'button'}
          loading={busy === 'save'}
          disabled={busy !== null}
          onClick={permanent ? undefined : save}
        >
          Save…
        </Button>
      </div>
    </form>
  )
}
