import { Banner, Button, Card, CardHeader, EmptyState, Field, Input, Toggle, useToast } from '@brxsys/ui-kit'
import { LockKeyhole } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState, useSyncExternalStore, type FormEvent } from 'react'
import { api, type Settings } from './api'
import {
  previewSound,
  setSoundSetting,
  soundSettings,
  soundSettingsSnapshot,
  subscribeSoundSettings,
  type SoundKind,
} from './chat/sounds'
import { session } from './session'

type Limit = keyof Settings

/** A setting's field: the default an empty field stands for (the backend's), the most it may be
 * (none: any), and the unit shown after it, singular and plural. */
type Spec = { key: Limit; label: string; fallback: number; max?: number; unit: [string, string] }

/** The subagent limits, in the page's order. */
const SUBAGENT_LIMITS: readonly Spec[] = [
  { key: 'max_subagents_per_session', label: 'Subagents per session', fallback: 3, unit: ['agent', 'agents'] },
  { key: 'max_subagents', label: 'Subagents in total', fallback: 6, unit: ['agent', 'agents'] },
]

/** How long a session nobody saved is kept. */
const SESSION_LIMITS: readonly Spec[] = [
  { key: 'temporary_session_days', label: 'Keep unsaved sessions for', fallback: 3, max: 90, unit: ['day', 'days'] },
]

const DESCRIPTION =
  'How many subagents may run at once. A session that would go over a limit is told to wait until one of its subagents finishes. Leave a field empty for the default.'

const SOUNDS_DESCRIPTION = "Sounds this browser plays when a session's run finishes or waits for your approval."

/** The sounds' switches, in the page's order. */
const SOUNDS: readonly { kind: SoundKind; label: string }[] = [
  { kind: 'done', label: 'When a run finishes' },
  { kind: 'approval', label: 'When a call needs approval' },
]

const SESSIONS_DESCRIPTION =
  'New sessions are temporary until you save them, move them into a folder or rename them. A temporary session is deleted once nothing has happened in it for this long. Leave the field empty for the default.'

type Drafts = Record<Limit, string>

/**
 * The fields' text, and for each field how often the user edited it since it was loaded or saved (0: not
 * edited). Save sends the edited fields, even one whose value equals what the page loaded: another tab
 * may have changed it since, and the user wants their value back. The count tells edits made while a
 * save was on its way from the ones it sent.
 */
type Form = { drafts: Drafts; edits: Record<Limit, number> }

const NO_EDITS: Record<Limit, number> = { max_subagents_per_session: 0, max_subagents: 0, temporary_session_days: 0 }

const draftsOf = (settings: Settings): Drafts => ({
  max_subagents_per_session: String(settings.max_subagents_per_session),
  max_subagents: String(settings.max_subagents),
  temporary_session_days: String(settings.temporary_session_days),
})

/** A field's value: its default when empty, null when it isn't a whole number from 1 to its most. */
function parse(draft: string, { fallback, max = Number.MAX_SAFE_INTEGER }: Spec): number | null {
  const trimmed = draft.trim()
  if (trimmed === '') return fallback
  if (!/^\d+$/.test(trimmed)) return null
  const value = Number(trimmed)
  return Number.isSafeInteger(value) && value >= 1 && value <= max ? value : null
}

/** The settings page the system shows in the agent's settings (`/settings`): the subagent limits,
 * how long temporary sessions are kept, and this browser's sounds. */
export function SettingsPage() {
  const state = useSyncExternalStore(session.subscribe, session.getState)
  const anonymous = state.status === 'anonymous'

  if (anonymous) {
    // The sounds are this browser's, so they don't need to know who you are.
    return (
      <>
        <main className="page-message">
          <EmptyState
            icon={<LockKeyhole />}
            title="Open the settings in brxsys"
            description="They need to know who you are, which the system tells them."
          />
        </main>
        <div className="settings">
          <SoundsCard />
        </div>
      </>
    )
  }
  return (
    <div className="settings">
      <Card>
        <CardHeader title="Subagents" description={DESCRIPTION} />
        <LimitsForm fields={SUBAGENT_LIMITS} />
      </Card>
      <Card>
        <CardHeader title="Temporary sessions" description={SESSIONS_DESCRIPTION} />
        <LimitsForm fields={SESSION_LIMITS} />
      </Card>
      <SoundsCard />
    </div>
  )
}

/** This browser's sounds: a switch for each, and a button that plays it. Kept in localStorage, so
 * another tab's change shows here too. */
function SoundsCard() {
  // The snapshot only tells when they change; the settings are read from storage.
  useSyncExternalStore(subscribeSoundSettings, soundSettingsSnapshot)
  const settings = soundSettings()
  return (
    <Card>
      <CardHeader title="Sounds" description={SOUNDS_DESCRIPTION} />
      <div className="settings-sounds">
        {SOUNDS.map(({ kind, label }) => (
          <div key={kind} className="settings-sound">
            <Toggle
              label={label}
              checked={settings[kind]}
              onChange={(event) => setSoundSetting(kind, event.target.checked)}
            />
            <Button size="sm" aria-label={`Play the sound ${label.toLowerCase()}`} onClick={() => previewSound(kind)}>
              Play
            </Button>
          </div>
        ))}
      </div>
    </Card>
  )
}

/** A form of some of the settings, saved on its own. */
function LimitsForm({ fields }: { fields: readonly Spec[] }) {
  const toast = useToast()
  const [form, setForm] = useState<Form | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let current = true
    api
      .settings()
      .then((loaded) => {
        if (!current) return
        setForm({ drafts: draftsOf(loaded), edits: NO_EDITS })
      })
      .catch((err: unknown) => current && setLoadError(err instanceof Error ? err.message : String(err)))
    return () => {
      current = false
    }
  }, [attempt])

  const retry = useCallback(() => {
    setLoadError(null)
    setAttempt((n) => n + 1)
  }, [])

  if (loadError) {
    return (
      <Banner
        className="settings-banner"
        title="Couldn't load the settings"
        actions={<Button onClick={retry}>Try again</Button>}
      >
        {loadError}
      </Banner>
    )
  }
  if (!form) return null
  const { drafts, edits } = form

  const values = Object.fromEntries(fields.map((spec) => [spec.key, parse(drafts[spec.key], spec)])) as Partial<
    Record<Limit, number | null>
  >
  const valid = fields.every(({ key }) => values[key] !== null)
  const changed = fields.some(({ key }) => edits[key] > 0)

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!valid || !changed || saving) return
    // Only the limits the user edited: another tab may have changed the others since this page loaded.
    const changes: Partial<Settings> = {}
    for (const { key } of fields) {
      const value = values[key]
      if (value !== null && edits[key] > 0) changes[key] = value
    }
    const sent = edits
    setSaving(true)
    try {
      const saved = await api.updateSettings(changes)
      // Show the saved values, but keep what the user typed while the save was on its way (unless it's
      // what was saved).
      const fresh = draftsOf(saved)
      setForm((current) => {
        const next: Form = { drafts: { ...fresh }, edits: { ...NO_EDITS } }
        if (current)
          for (const { key } of fields)
            if (current.edits[key] !== sent[key] && current.drafts[key] !== fresh[key]) {
              next.drafts[key] = current.drafts[key]
              next.edits[key] = current.edits[key]
            }
        return next
      })
      setSaveError(null)
      toast({ tone: 'green', message: 'Saved' })
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err))
    } finally {
      setSaving(false)
    }
  }

  const perSession = values.max_subagents_per_session
  const total = values.max_subagents
  const hints: Record<Limit, string> = {
    max_subagents_per_session:
      perSession != null && total != null && perSession > total
        ? `The total limit of ${total} comes first.`
        : 'Running at once in one session.',
    max_subagents: 'Running at once across all sessions.',
    temporary_session_days: 'Without a message or a reply. Saved sessions stay until you delete them.',
  }

  return (
    <form className="settings-form" noValidate onSubmit={(event) => void submit(event)}>
      {fields.map(({ key, label, fallback, max, unit }) => {
        const value = values[key]
        return (
          <Field
            key={key}
            label={label}
            hint={hints[key]}
            error={
              value !== null
                ? undefined
                : max === undefined
                  ? `A whole number of at least 1, or empty for the default (${fallback}).`
                  : `A whole number from 1 to ${max}, or empty for the default (${fallback}).`
            }
          >
            <Input
              // Text rather than a number input: a number input reports what it can't parse as empty,
              // which would read as "the default" instead of showing the error.
              type="text"
              inputMode="numeric"
              autoComplete="off"
              aria-label={label}
              placeholder={`Default: ${fallback}`}
              value={drafts[key]}
              invalid={value === null}
              trailing={drafts[key].trim() === '' || value == null ? undefined : value === 1 ? unit[0] : unit[1]}
              onChange={(event) => {
                const text = event.target.value
                setForm((current) => current && { ...current, drafts: { ...current.drafts, [key]: text } })
              }}
              // Count every edit, also one that types over the value with the same text (React's onChange
              // skips those): it's how a stale page sets a limit back to the value it loaded.
              onInput={() =>
                setForm((current) => current && { ...current, edits: { ...current.edits, [key]: current.edits[key] + 1 } })
              }
            />
          </Field>
        )
      })}
      {saveError && (
        <Banner className="settings-banner" title="Couldn't save the settings">
          {saveError}
        </Banner>
      )}
      <div className="settings-actions">
        <Button type="submit" variant="primary" loading={saving} disabled={!valid || !changed || saving}>
          Save
        </Button>
      </div>
    </form>
  )
}
