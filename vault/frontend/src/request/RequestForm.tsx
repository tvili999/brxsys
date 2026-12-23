import { Banner, Button, Input, Select } from '@brxsys/ui-kit'
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { api, ApiError, errorMessage, readBase64, type SavedRequest } from '../api'
import { IGNORED, LITERAL } from '../inputs'
import type { AskedField, Params } from './params'
import { RequestField, type Entered } from './RequestField'

const HOUR = 3600
const DURATIONS = [
  { seconds: HOUR, label: '1 hour' },
  { seconds: 24 * HOUR, label: '24 hours' },
  { seconds: 7 * 24 * HOUR, label: '7 days' },
]

/** The key of the entry's name among the errors: no field can have it. */
const NAME = ' name'

/** What's wrong with a permanent entry's name, as the vault checks it. */
function nameProblem(name: string) {
  if (!name) return 'Give it a name'
  if (name.startsWith('tmp-')) return 'Names starting with tmp- are for temporary entries'
  if (name.length > 64) return 'Use at most 64 characters'
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(name)) {
    return 'Use only lowercase letters and digits, with single dashes between them'
  }
}

const isEmpty = ({ value, file }: Entered) => !file && !value.trim()

/** The form itself. What was typed stays through every error; it's gone once it's saved. */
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
  const [keep, setKeep] = useState(params.keep ?? 'temporary')
  const [expiresIn, setExpiresIn] = useState(24 * HOUR)
  const [name, setName] = useState(params.name ?? '')
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [failed, setFailed] = useState<{ title: string; message: string } | null>(null)
  const [busy, setBusy] = useState<'save' | 'decline' | null>(null)
  /** Set at once, unlike the state: a double click comes before the next render. */
  const running = useRef(false)
  const form = useRef<HTMLFormElement>(null)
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

  const run = async (what: 'save' | 'decline', title: string, action: () => Promise<void>) => {
    if (running.current) return
    running.current = true
    setBusy(what)
    setFailed(null)
    try {
      await action()
    } catch (err) {
      // The temporary ones' only conflict is that there are too many.
      if (what === 'save' && keep === 'permanent' && err instanceof ApiError && err.status === 409) {
        showErrors({ [NAME]: errorMessage(err) })
      } else setFailed({ title, message: errorMessage(err) })
    } finally {
      running.current = false
      setBusy(null)
    }
  }

  const save = (event: FormEvent) => {
    event.preventDefault()
    const wrong: Record<string, string> = {}
    for (const field of params.fields) {
      if (field.required !== false && isEmpty(entered[field.name])) {
        wrong[field.name] = field.type === 'file' ? 'Choose a file' : 'Fill this in'
      }
    }
    const problem = keep === 'permanent' && nameProblem(name.trim())
    if (problem) wrong[NAME] = problem
    if (Object.keys(wrong).length > 0) return showErrors(wrong)
    setErrors({})
    void run('save', 'Couldn’t save it', async () => {
      const values = await Promise.all(
        params.fields
          .filter((field) => !isEmpty(entered[field.name]))
          .map(async ({ name }) => {
            const { value, file } = entered[name]
            if (!file) return { name, value }
            return { name, file: { name: file.name, type: file.type, content: await readBase64(file) } }
          }),
      )
      const as =
        keep === 'permanent' ? { permanent: { name: name.trim() } } : { temporary: { expires_in: expiresIn } }
      onSaved(await api<SavedRequest>('request', { method: 'POST', body: { params, values, keep: as } }))
    })
  }

  return (
    <form
      ref={form}
      className="request-form"
      aria-label={params.title}
      autoComplete="off"
      noValidate
      {...IGNORED}
      onSubmit={save}
    >
      <div className="show-header">
        <span className="show-title">{params.title}</span>
        {params.reason && <span className="request-reason">{params.reason}</span>}
        <span className="show-quiet">
          The agent asked for this. What you enter is stored in the vault, not sent in the chat.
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

      <fieldset className="request-keep">
        <legend className="bx-field-label">Keep it</legend>
        <label className="request-option">
          <input type="radio" name="keep" checked={keep === 'temporary'} onChange={() => setKeep('temporary')} />
          For a while, then it deletes itself
        </label>
        {keep === 'temporary' && (
          <div className="request-chosen">
            <Select
              aria-label="For how long"
              value={expiresIn}
              onChange={(event) => setExpiresIn(Number(event.target.value))}
            >
              {DURATIONS.map(({ seconds, label }) => (
                <option key={seconds} value={seconds}>
                  {label}
                </option>
              ))}
            </Select>
          </div>
        )}
        <label className="request-option">
          <input type="radio" name="keep" checked={keep === 'permanent'} onChange={() => setKeep('permanent')} />
          Permanently, under a name
        </label>
        {keep === 'permanent' && (
          <div className="request-chosen">
            <Input
              mono
              aria-label="Name in the vault"
              aria-describedby="keep-hint"
              value={name}
              invalid={errors[NAME] !== undefined}
              onChange={(event) => {
                setName(event.target.value)
                clearError(NAME)
              }}
              placeholder="gitlab-login"
              autoComplete="off"
              {...LITERAL}
              {...IGNORED}
            />
            {errors[NAME] !== undefined && (
              <span className="bx-field-error" role="alert">
                {errors[NAME]}
              </span>
            )}
            <span className="bx-field-hint" id="keep-hint">
              Lowercase letters, digits and dashes. It’s shared with everyone: agents and your environments can
              read it.
            </span>
          </div>
        )}
      </fieldset>

      {failed && <Banner title={failed.title}>{failed.message}</Banner>}
      <div className="show-actions">
        <Button variant="primary" type="submit" loading={busy === 'save'} disabled={busy !== null}>
          Save
        </Button>
        <Button
          variant="ghost"
          loading={busy === 'decline'}
          disabled={busy !== null}
          onClick={() => void run('decline', 'Couldn’t decline', onDecline)}
        >
          Decline
        </Button>
      </div>
    </form>
  )
}
