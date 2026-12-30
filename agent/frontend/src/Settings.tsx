import { Banner, Button, Card, CardHeader, EmptyState, Field, Input, Select, useToast } from '@brxsys/ui-kit'
import { LockKeyhole } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState, useSyncExternalStore, type FormEvent } from 'react'
import {
  api,
  type Effort,
  type ModelChoice,
  type Provider,
  type RecognizerChoice,
  type RecognizerProvider,
  type Settings,
  type Sounds,
  type VoiceChoice,
  type VoicePreferences,
  type VoiceProvider,
} from './api'
import { EFFORT_LABELS, offered, sameChoice } from './chat/models'
import {
  checkSoundFile,
  previewSound,
  setSoundSetting,
  soundSettings,
  soundSettingsSnapshot,
  subscribeSoundSettings,
  type PlayWhen,
  type SoundKind,
} from './chat/sounds'
import { CUSTOM, SOUND_SETS } from './chat/soundSets'
import { OwnVoice } from './OwnVoice'
import { RoutesCard } from './Routes'
import { session } from './session'
import type { Language } from './voice/recognition'
import { LANGUAGE_NAMES } from './voice/sentences'
import { browserVoice } from './voice/sound'

/** The settings that are whole numbers, each a field of a limits form. */
type Limit = Exclude<keyof Settings, 'default_model' | 'voice_model' | 'speech_to_text' | 'work_in_branches'>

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

const DEFAULT_MODEL_DESCRIPTION =
  'The model new sessions start with, for everyone. You can still pick another one in a session. With no default, a new session starts with the model you used last.'

const BRANCHES_DESCRIPTION =
  'Whether new sessions work in branches, for everyone, also those that packages start. Long side jobs then run in a branch of the session, which knows its whole conversation, and only their result comes back. Finished work is folded to a note once you move on to something else. You can still change it in each session.'

const VOICE_MODEL_DESCRIPTION =
  "The model that answers in the voice panel and writes the draft, for everyone. A mid-size one such as Sonnet suits it best: small ones forget more, and aren't always faster. With none chosen, it's the small model of the session's provider, at its lowest effort."

const TALK_DESCRIPTION =
  'Who answers you in the voice panel, for you, on every device. A separate model is told the last messages of the session. The session itself knows all it has read and done, and what you ask for goes to it by itself, after a few seconds in which you can stop it. You can talk on while it works, and hear when it’s done.'

const SPEECH_DESCRIPTION =
  "What turns speech into text in the voice panel, for everyone. The browser usually sends the audio to its vendor, such as Google, Microsoft or Apple. A provider's model gets it instead when you choose one here, and nothing else does while that isn't there."

const SPOKEN_DESCRIPTION =
  "The voices that read the voice panel's answers aloud, for you, on every device. Turn it on and off with the speaker button in the panel. Each language has its own voice, and no other one reads while that isn't there. Some of the browser's voices send the text to its vendor."

const SOUNDS_DESCRIPTION =
  "Sounds for when a session's run finishes or waits for your approval. When they play is set for this browser; the sounds you choose are yours on every device."

/** The sounds' events, in the page's order. */
const SOUNDS: readonly { kind: SoundKind; label: string }[] = [
  { kind: 'done', label: 'When a run finishes' },
  { kind: 'approval', label: 'When a call needs approval' },
]

/** When a sound can play, in the select's order, and what the less obvious ones mean. */
const PLAY_WHEN: readonly { when: PlayWhen; label: string; hint?: string }[] = [
  { when: 'always', label: 'Always' },
  {
    when: 'session',
    label: 'If session is inactive',
    hint: "Another session is open, or brxsys isn't the browser's current tab.",
  },
  { when: 'app', label: 'If brxsys is inactive', hint: "It isn't the browser's current tab." },
  { when: 'never', label: 'Never' },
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

/** The settings page the system shows in the agent's settings (`/settings`): the default model, the
 * voice panel's, its speech recognition and its voices, the subagent limits, whether
 * sessions work in branches, how long temporary sessions are kept, and the sounds. */
export function SettingsPage() {
  const state = useSyncExternalStore(session.subscribe, session.getState)
  const anonymous = state.status === 'anonymous'

  if (anonymous) {
    // The sounds' switches are this browser's, so they don't need to know who you are.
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
          <SoundsCard signedIn={false} />
        </div>
      </>
    )
  }
  return (
    <div className="settings">
      <Card>
        <CardHeader title="Default model" description={DEFAULT_MODEL_DESCRIPTION} />
        <ModelForm setting="default_model" none="None" missingNote="new sessions use the model used last" />
      </Card>
      <Card>
        <CardHeader title="Voice conversation" description={TALK_DESCRIPTION} />
        <TalkForm />
      </Card>
      <Card>
        <CardHeader title="Voice model" description={VOICE_MODEL_DESCRIPTION} />
        <ModelForm setting="voice_model" none="The session provider's small model" missingNote="the voice panel can't answer" />
      </Card>
      <Card>
        <CardHeader title="Speech to text" description={SPEECH_DESCRIPTION} />
        <SpeechForm />
      </Card>
      <Card>
        <CardHeader title="Spoken answers" description={SPOKEN_DESCRIPTION} />
        <VoicesForm />
      </Card>
      <Card>
        <CardHeader title="Subagents" description={DESCRIPTION} />
        <LimitsForm fields={SUBAGENT_LIMITS} />
      </Card>
      <Card>
        <CardHeader title="Work in branches" description={BRANCHES_DESCRIPTION} />
        <BranchesForm />
      </Card>
      <Card>
        <CardHeader title="Temporary sessions" description={SESSIONS_DESCRIPTION} />
        <LimitsForm fields={SESSION_LIMITS} />
      </Card>
      <RoutesCard />
      <SoundsCard signedIn />
    </div>
  )
}

/** The sounds: when each plays and a button that plays it, and which sounds they are. When they play
 * is this browser's, kept in localStorage, so another tab's change shows here too; the sounds are
 * the user's, so without one they're the default set's. */
function SoundsCard({ signedIn }: { signedIn: boolean }) {
  /** The user's choice, once it's loaded. */
  const [sounds, setSounds] = useState<Sounds | null>(null)
  // The snapshot only tells when they change; the settings are read from storage.
  useSyncExternalStore(subscribeSoundSettings, soundSettingsSnapshot)
  const settings = soundSettings()
  return (
    <Card>
      <CardHeader title="Sounds" description={SOUNDS_DESCRIPTION} />
      <div className="settings-sounds">
        {SOUNDS.map(({ kind, label }) => (
          <Field key={kind} label={label} hint={PLAY_WHEN.find(({ when }) => when === settings[kind])?.hint}>
            <div className="settings-sound settings-sound-timing">
              <Select
                aria-label={label}
                shellClassName="settings-sound-when"
                value={settings[kind]}
                onChange={(event) => setSoundSetting(kind, event.target.value as PlayWhen)}
              >
                {PLAY_WHEN.map(({ when, label }) => (
                  <option key={when} value={when}>
                    {label}
                  </option>
                ))}
              </Select>
              <Button
                size="sm"
                aria-label={`Play the sound ${label.toLowerCase()}`}
                onClick={() => previewSound(kind, sounds)}
              >
                Play
              </Button>
            </div>
          </Field>
        ))}
      </div>
      {signedIn && <SoundPicker sounds={sounds} onChange={setSounds} />}
    </Card>
  )
}

/** Which sounds play: a set, or the user's own file for each event. Each change is saved at once. */
function SoundPicker({ sounds, onChange }: { sounds: Sounds | null; onChange: (sounds: Sounds) => void }) {
  const [error, setError] = useState<{ title: string; message: string } | null>(null)
  const [loadFailed, setLoadFailed] = useState(false)
  const [saving, setSaving] = useState(false)
  /** The set picked last, until it's saved. */
  const [picked, setPicked] = useState<string | null>(null)
  /** The changes on their way, and how many they are. */
  const queue = useRef({ last: Promise.resolve(), length: 0 })
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let current = true
    api
      .sounds()
      .then((loaded) => current && onChange(loaded))
      .catch((err: unknown) => {
        if (!current) return
        setLoadFailed(true)
        setError({ title: "Couldn't load your sounds", message: err instanceof Error ? err.message : String(err) })
      })
    return () => {
      current = false
    }
  }, [attempt, onChange])

  /** Makes a change once the ones before it are done. Nothing is disabled meanwhile, as that would
   * take the keyboard's focus from it. */
  const save = (title: string, change: () => Promise<Sounds>) => {
    const make = async () => {
      setError(null)
      try {
        onChange(await change())
      } catch (err) {
        setError({ title, message: err instanceof Error ? err.message : String(err) })
      }
      queue.current.length -= 1
      if (queue.current.length > 0) return
      setSaving(false)
      setPicked(null)
    }
    setSaving(true)
    queue.current.length += 1
    queue.current.last = queue.current.last.then(make)
  }

  const retry = () => {
    setError(null)
    setLoadFailed(false)
    setAttempt((n) => n + 1)
  }

  return (
    <div className="settings-sounds">
      {sounds && (
        <Field label="Sound set">
          <Select
            aria-label="Sound set"
            value={picked ?? sounds.set}
            onChange={(event) => {
              const set = event.target.value
              setPicked(set)
              save("Couldn't save your choice", () => api.chooseSounds(set))
            }}
          >
            {SOUND_SETS.map(({ id, name }) => (
              <option key={id} value={id}>
                {name}
              </option>
            ))}
            <option value={CUSTOM}>Custom</option>
          </Select>
        </Field>
      )}
      {sounds?.set === CUSTOM &&
        SOUNDS.map(({ kind, label }) => (
          <CustomSoundRow
            key={kind}
            label={label}
            name={sounds.custom[kind]?.name ?? null}
            busy={saving}
            onPick={(file) =>
              save(`Couldn't use ${file.name}`, async () => {
                await checkSoundFile(file)
                return api.uploadSound(kind, file)
              })
            }
            onRemove={() => save("Couldn't remove the sound", () => api.deleteSound(kind))}
          />
        ))}
      {error && (
        <Banner
          className="settings-banner"
          title={error.title}
          actions={loadFailed ? <Button onClick={retry}>Try again</Button> : undefined}
        >
          {error.message}
        </Banner>
      )}
    </div>
  )
}

/** The user's own sound for an event: its file, and buttons to choose and remove it. */
function CustomSoundRow({
  label,
  name,
  busy,
  onPick,
  onRemove,
}: {
  label: string
  /** Its file's name; null when there's none. */
  name: string | null
  /** A change is being saved: the buttons do nothing, but keep the focus. */
  busy: boolean
  onPick: (file: File) => void
  onRemove: () => void
}) {
  const input = useRef<HTMLInputElement>(null)
  const choose = useRef<HTMLButtonElement>(null)
  const removing = useRef(false)
  const event = label.toLowerCase()

  // The Remove button goes with the file: its focus moves to the one that stays.
  useEffect(() => {
    if (name !== null || !removing.current) return
    removing.current = false
    if (document.activeElement === document.body) choose.current?.focus()
  }, [name])

  return (
    <div className="settings-sound">
      <div className="settings-sound-file">
        <span>{label}</span>
        <span className="settings-sound-name" title={name ?? undefined}>
          {name ?? `No file: ${SOUND_SETS[0].name} plays`}
        </span>
      </div>
      <input
        ref={input}
        type="file"
        accept="audio/*"
        hidden
        onChange={(change) => {
          const file = change.target.files?.[0]
          if (file) onPick(file)
          // Reset, so choosing the same file again still fires a change.
          change.target.value = ''
        }}
      />
      <div className="settings-sound-actions">
        <Button
          ref={choose}
          size="sm"
          aria-disabled={busy}
          aria-label={`${name === null ? 'Choose' : 'Replace'} the sound ${event}`}
          onClick={() => {
            if (!busy) input.current?.click()
          }}
        >
          {name === null ? 'Choose file' : 'Replace'}
        </Button>
        {name !== null && (
          <Button
            size="sm"
            aria-disabled={busy}
            aria-label={`Remove the sound ${event}`}
            onClick={() => {
              if (busy) return
              removing.current = true
              onRemove()
            }}
          >
            Remove
          </Button>
        )}
      </div>
    </div>
  )
}

/** A model select's value for none chosen. */
const NONE = ''

/** A model select's value for a provider's model. */
const modelKey = (provider: string, model: string) => JSON.stringify([provider, model])

/**
 * A setting that's a model: a provider's model and its effort, or none, saved on its own. A saved one
 * no provider offers now stays selected, with a warning, until the user picks another.
 */
function ModelForm({
  setting,
  none,
  missingNote,
}: {
  setting: 'default_model' | 'voice_model'
  /** What choosing none means. */
  none: string
  /** What happens while no provider offers the saved one. */
  missingNote: string
}) {
  const toast = useToast()
  const [loaded, setLoaded] = useState<{ providers: Provider[]; saved: ModelChoice | null } | null>(null)
  /** What the form shows; the saved one until the user picks another. */
  const [choice, setChoice] = useState<ModelChoice | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let current = true
    Promise.all([api.providers(), api.settings()])
      .then(([providers, settings]) => {
        if (!current) return
        setLoaded({ providers, saved: settings[setting] })
        setChoice(settings[setting])
      })
      .catch((err: unknown) => current && setLoadError(err instanceof Error ? err.message : String(err)))
    return () => {
      current = false
    }
  }, [attempt, setting])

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
  if (!loaded) return null
  const { providers, saved } = loaded

  const chosen = offered(providers, choice)
  /** The saved one, when no provider offers it now. */
  const missing = saved && !offered(providers, saved) ? saved : null
  const changed = !sameChoice(choice, saved)

  const pickModel = (value: string) => {
    if (value === NONE) return setChoice(null)
    const [providerId, modelId] = JSON.parse(value) as [string, string]
    const picked = offered(providers, { provider: providerId, model: modelId, effort: null })
    if (!picked) {
      // The saved one that isn't offered: back to it as it was.
      if (missing) setChoice(missing)
      return
    }
    // Another model keeps the effort where it takes it, else gets its own default.
    const effort = choice?.effort && picked.model.efforts.includes(choice.effort) ? choice.effort : null
    setChoice({ provider: picked.provider.id, model: picked.model.id, effort })
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!changed || saving) return
    setSaving(true)
    try {
      const settings = await api.updateSettings({ [setting]: choice })
      setLoaded((current) => current && { ...current, saved: settings[setting] })
      setChoice(settings[setting])
      setSaveError(null)
      toast({ tone: 'green', message: 'Saved' })
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err))
    } finally {
      setSaving(false)
    }
  }

  const defaultEffort = chosen?.model.default_effort
  return (
    <form className="settings-form" noValidate onSubmit={(event) => void submit(event)}>
      {missing && (
        <Banner
          tone="peach"
          className="settings-banner"
          title={`${missing.model} isn't offered now; ${missingNote}`}
        >
          {`It applies again once ${missing.provider} offers it, unless you pick another.`}
        </Banner>
      )}
      <Field label="Model" hint={chosen ? `From ${chosen.provider.name}.` : undefined}>
        <Select
          aria-label="Model"
          value={choice ? modelKey(choice.provider, choice.model) : NONE}
          onChange={(event) => pickModel(event.target.value)}
        >
          <option value={NONE}>{none}</option>
          {missing && (
            <option value={modelKey(missing.provider, missing.model)}>{`${missing.model} (not offered now)`}</option>
          )}
          {providers.map((provider) => (
            <optgroup key={provider.id} label={provider.dev ? `${provider.name} (Dev)` : provider.name}>
              {provider.models.map((model) => (
                <option key={model.id} value={modelKey(provider.id, model.id)} title={model.hint}>
                  {model.name}
                </option>
              ))}
            </optgroup>
          ))}
        </Select>
      </Field>
      {chosen && chosen.model.efforts.length > 0 && (
        <Field label="Effort">
          <Select
            aria-label="Effort"
            value={choice?.effort ?? NONE}
            onChange={(event) =>
              setChoice((current) => current && { ...current, effort: (event.target.value || null) as Effort | null })
            }
          >
            <option value={NONE}>
              {defaultEffort ? `The model's default (${EFFORT_LABELS[defaultEffort]})` : "The model's default"}
            </option>
            {chosen.model.efforts.map((effort) => (
              <option key={effort} value={effort}>
                {EFFORT_LABELS[effort]}
              </option>
            ))}
          </Select>
        </Field>
      )}
      {saveError && (
        <Banner className="settings-banner" title="Couldn't save the settings">
          {saveError}
        </Banner>
      )}
      <div className="settings-actions">
        <Button type="submit" variant="primary" loading={saving} disabled={!changed || saving}>
          Save
        </Button>
      </div>
    </form>
  )
}

type Talk = Pick<VoicePreferences, 'talk_with' | 'session_effort'>

/** Whom the user talks with in the voice panel: the separate model, or the session itself, with the effort
 * it answers at. */
function TalkForm() {
  const toast = useToast()
  const [saved, setSaved] = useState<Talk | null>(null)
  const [choice, setChoice] = useState<Talk | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let current = true
    api.voice
      .preferences()
      .then(({ talk_with, session_effort }) => {
        if (!current) return
        setSaved({ talk_with, session_effort })
        setChoice({ talk_with, session_effort })
      })
      .catch((err: unknown) => current && setLoadError(err instanceof Error ? err.message : String(err)))
    return () => {
      current = false
    }
  }, [attempt])

  if (loadError) {
    return (
      <Banner
        className="settings-banner"
        title="Couldn't load the settings"
        actions={
          <Button
            onClick={() => {
              setLoadError(null)
              setAttempt((n) => n + 1)
            }}
          >
            Try again
          </Button>
        }
      >
        {loadError}
      </Banner>
    )
  }
  if (!saved || !choice) return null
  const withSession = choice.talk_with === 'session'
  const changed = choice.talk_with !== saved.talk_with || choice.session_effort !== saved.session_effort

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!changed || saving) return
    setSaving(true)
    try {
      const { talk_with, session_effort } = await api.voice.prefer(choice)
      setSaved({ talk_with, session_effort })
      setChoice({ talk_with, session_effort })
      setSaveError(null)
      toast({ tone: 'green', message: 'Saved' })
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form className="settings-form" noValidate onSubmit={(event) => void submit(event)}>
      <Field
        label="Talk with"
        hint={withSession ? 'It answers with the session’s model, and there’s no draft. The voice model isn’t used then.' : undefined}
      >
        <Select
          aria-label="Talk with"
          value={choice.talk_with}
          onChange={(event) => setChoice({ ...choice, talk_with: event.target.value as Talk['talk_with'] })}
        >
          <option value="model">A separate model</option>
          <option value="session">The session itself (experimental)</option>
        </Select>
      </Field>
      {withSession && (
        <Field label="Effort for voice" hint="The session’s own effort stays as it is. A low one answers fastest.">
          <Select
            aria-label="Effort for voice"
            value={choice.session_effort}
            onChange={(event) => setChoice({ ...choice, session_effort: event.target.value as Effort })}
          >
            {Object.entries(EFFORT_LABELS).map(([effort, label]) => (
              <option key={effort} value={effort}>
                {label}
              </option>
            ))}
          </Select>
        </Field>
      )}
      {saveError && (
        <Banner className="settings-banner" title="Couldn't save the settings">
          {saveError}
        </Banner>
      )}
      <div className="settings-actions">
        <Button type="submit" variant="primary" loading={saving} disabled={!changed || saving}>
          Save
        </Button>
      </div>
    </form>
  )
}

/** Whether new sessions work in branches, saved on its own. */
function BranchesForm() {
  const toast = useToast()
  const [saved, setSaved] = useState<boolean | null>(null)
  const [on, setOn] = useState(false)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let current = true
    api
      .settings()
      .then(({ work_in_branches }) => {
        if (!current) return
        setSaved(work_in_branches)
        setOn(work_in_branches)
      })
      .catch((err: unknown) => current && setLoadError(err instanceof Error ? err.message : String(err)))
    return () => {
      current = false
    }
  }, [attempt])

  if (loadError) {
    const retry = () => {
      setLoadError(null)
      setAttempt((n) => n + 1)
    }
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
  if (saved === null) return null

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (on === saved || saving) return
    setSaving(true)
    try {
      const { work_in_branches } = await api.updateSettings({ work_in_branches: on })
      setSaved(work_in_branches)
      setOn(work_in_branches)
      setSaveError(null)
      toast({ tone: 'green', message: 'Saved' })
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form className="settings-form" noValidate onSubmit={(event) => void submit(event)}>
      <Field label="New sessions">
        <Select
          aria-label="Work in branches in new sessions"
          value={on ? 'on' : 'off'}
          onChange={(event) => setOn(event.target.value === 'on')}
        >
          <option value="off">Off</option>
          <option value="on">On</option>
        </Select>
      </Field>
      {saveError && (
        <Banner className="settings-banner" title="Couldn't save the settings">
          {saveError}
        </Banner>
      )}
      <div className="settings-actions">
        <Button type="submit" variant="primary" loading={saving} disabled={on === saved || saving}>
          Save
        </Button>
      </div>
    </form>
  )
}

/** The languages of a model, by name. */
function languageNames(codes: readonly string[]) {
  const names = new Intl.DisplayNames('en', { type: 'language' })
  return codes.map((code) => names.of(code) ?? code).join(', ')
}

/** What recognizes speech: the browser, or a model of a speech-to-text provider. A saved one that isn't
 * there now stays selected, with a warning, until the user picks another. */
function SpeechForm() {
  const toast = useToast()
  const [loaded, setLoaded] = useState<{ providers: RecognizerProvider[]; saved: RecognizerChoice | null } | null>(null)
  const [choice, setChoice] = useState<RecognizerChoice | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let current = true
    Promise.all([api.voice.recognizers(), api.settings()])
      .then(([providers, { speech_to_text: saved }]) => {
        if (!current) return
        setLoaded({ providers, saved })
        setChoice(saved)
      })
      .catch((err: unknown) => current && setLoadError(err instanceof Error ? err.message : String(err)))
    return () => {
      current = false
    }
  }, [attempt])

  if (loadError) {
    return (
      <Banner
        className="settings-banner"
        title="Couldn't load the settings"
        actions={
          <Button
            onClick={() => {
              setLoadError(null)
              setAttempt((n) => n + 1)
            }}
          >
            Try again
          </Button>
        }
      >
        {loadError}
      </Banner>
    )
  }
  if (!loaded) return null
  const { providers, saved } = loaded

  const keyOf = (one: RecognizerChoice | null) => (one ? modelKey(one.provider, one.model) : NONE)
  const find = (one: RecognizerChoice | null) => {
    const provider = providers.find(({ id }) => id === one?.provider)
    const model = provider?.models.find(({ id }) => id === one?.model)
    return provider && model ? { provider, model } : null
  }
  const chosen = find(choice)
  /** The saved one, when it isn't there now. */
  const missing = saved && !find(saved) ? saved : null
  const changed = keyOf(choice) !== keyOf(saved)

  const pick = (value: string) => {
    if (value === NONE) return setChoice(null)
    const [provider, model] = JSON.parse(value) as [string, string]
    setChoice({ provider, model })
  }

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!changed || saving) return
    setSaving(true)
    try {
      const { speech_to_text: now } = await api.updateSettings({ speech_to_text: choice })
      setLoaded((current) => current && { ...current, saved: now })
      setChoice(now)
      setSaveError(null)
      toast({ tone: 'green', message: 'Saved' })
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err))
    } finally {
      setSaving(false)
    }
  }

  const hint = chosen
    ? `From ${chosen.provider.name}. Knows ${languageNames(chosen.model.languages)}.`
    : providers.length === 0 && !missing
      ? 'To choose a model, install a speech-to-text provider and download one in its settings.'
      : undefined
  return (
    <>
      <form className="settings-form" noValidate onSubmit={(event) => void submit(event)}>
        {missing && (
          <Banner
            tone="peach"
            className="settings-banner"
            title={`${missing.model} isn't there now; the voice panel can't listen`}
          >
            {`It works again once ${missing.provider} has it, unless you pick another.`}
          </Banner>
        )}
        <Field label="Recognizer" hint={hint}>
          <Select aria-label="Recognizer" value={keyOf(choice)} onChange={(event) => pick(event.target.value)}>
            <option value={NONE}>The browser's</option>
            {missing && <option value={keyOf(missing)}>{`${missing.model} (not there now)`}</option>}
            {providers.map((provider) => (
              <optgroup key={provider.id} label={provider.dev ? `${provider.name} (Dev)` : provider.name}>
                {provider.models.map((model) => (
                  <option key={model.id} value={modelKey(provider.id, model.id)}>
                    {model.name}
                  </option>
                ))}
              </optgroup>
            ))}
          </Select>
        </Field>
        {saveError && (
          <Banner className="settings-banner" title="Couldn't save the settings">
            {saveError}
          </Banner>
        )}
        <div className="settings-actions">
          <Button type="submit" variant="primary" loading={saving} disabled={!changed || saving}>
            Save
          </Button>
        </div>
      </form>
      <OwnVoice recognizer={keyOf(saved)} />
    </>
  )
}

const SPOKEN_LANGUAGES: readonly Language[] = ['hu', 'en']

/** What reads the voice panel's answers aloud, in each language: the browser, or a voice of a
 * text-to-speech provider. A saved one that isn't there now stays selected, with a warning. */
function VoicesForm() {
  const toast = useToast()
  const [loaded, setLoaded] = useState<{ providers: VoiceProvider[]; saved: VoicePreferences['voices'] } | null>(null)
  const [choice, setChoice] = useState<VoicePreferences['voices']>({ hu: null, en: null })
  /** The languages this browser has no voice for. */
  const [silent, setSilent] = useState<readonly Language[]>([])
  const [loadError, setLoadError] = useState<string | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    let current = true
    Promise.all([api.voice.voices(), api.voice.preferences()])
      .then(([providers, { voices: saved }]) => {
        if (!current) return
        setLoaded({ providers, saved })
        setChoice(saved)
      })
      .catch((err: unknown) => current && setLoadError(err instanceof Error ? err.message : String(err)))
    return () => {
      current = false
    }
  }, [attempt])
  useEffect(() => {
    let current = true
    void Promise.all(SPOKEN_LANGUAGES.map(browserVoice)).then((voices) => {
      if (current) setSilent(SPOKEN_LANGUAGES.filter((_, index) => !voices[index]))
    })
    return () => {
      current = false
    }
  }, [])

  if (loadError) {
    return (
      <Banner
        className="settings-banner"
        title="Couldn't load the settings"
        actions={
          <Button
            onClick={() => {
              setLoadError(null)
              setAttempt((n) => n + 1)
            }}
          >
            Try again
          </Button>
        }
      >
        {loadError}
      </Banner>
    )
  }
  if (!loaded) return null
  const { providers, saved } = loaded

  const keyOf = (one: VoiceChoice | null) => (one ? modelKey(one.provider, one.voice) : NONE)
  const find = (one: VoiceChoice | null) => {
    const provider = providers.find(({ id }) => id === one?.provider)
    const voice = provider?.voices.find(({ id }) => id === one?.voice)
    return provider && voice ? { provider, voice } : null
  }
  const changed = SPOKEN_LANGUAGES.filter((language) => keyOf(choice[language]) !== keyOf(saved[language]))

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (changed.length === 0 || saving) return
    setSaving(true)
    try {
      // Only those: one that isn't there now couldn't be saved again.
      const voices = Object.fromEntries(changed.map((language) => [language, choice[language]]))
      const { voices: now } = await api.voice.prefer({ voices })
      setLoaded((current) => current && { ...current, saved: now })
      setChoice(now)
      setSaveError(null)
      toast({ tone: 'green', message: 'Saved' })
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form className="settings-form" noValidate onSubmit={(event) => void submit(event)}>
      {SPOKEN_LANGUAGES.map((language) => {
        const name = LANGUAGE_NAMES[language]
        const chosen = find(choice[language])
        const before = saved[language]
        const missing = before && !find(before) ? before : null
        const hint = chosen
          ? `From ${chosen.provider.name}.`
          : missing && keyOf(choice[language]) === keyOf(missing)
            ? `It isn't there now, so ${name} answers aren't read. It works again once ${missing.provider} has it.`
            : choice[language] === null && silent.includes(language)
              ? `This browser has no ${name} voice. Install a text-to-speech provider and download one in its settings, or choose one here.`
              : undefined
        const offered = providers
          .map((provider) => ({ ...provider, voices: provider.voices.filter(({ languages }) => languages.includes(language)) }))
          .filter(({ voices }) => voices.length > 0)
        return (
          <Field key={language} label={name} hint={hint}>
            <Select
              aria-label={`${name} voice`}
              value={keyOf(choice[language])}
              onChange={({ target: { value } }) => {
                const [provider, voice] = value === NONE ? [] : (JSON.parse(value) as [string, string])
                setChoice({ ...choice, [language]: provider && voice ? { provider, voice } : null })
              }}
            >
              <option value={NONE}>The browser's</option>
              {missing && <option value={keyOf(missing)}>{`${missing.voice} (not there now)`}</option>}
              {offered.map(({ id, name, dev, voices }) => (
                <optgroup key={id} label={dev ? `${name} (Dev)` : name}>
                  {voices.map((voice) => (
                    <option key={voice.id} value={modelKey(id, voice.id)}>
                      {voice.name}
                    </option>
                  ))}
                </optgroup>
              ))}
            </Select>
          </Field>
        )
      })}
      {saveError && (
        <Banner className="settings-banner" title="Couldn't save the settings">
          {saveError}
        </Banner>
      )}
      <div className="settings-actions">
        <Button type="submit" variant="primary" loading={saving} disabled={changed.length === 0 || saving}>
          Save
        </Button>
      </div>
    </form>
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
