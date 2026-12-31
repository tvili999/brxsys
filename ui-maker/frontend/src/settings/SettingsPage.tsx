import { Banner, Button, Card, CardHeader, Field, Select, Stat } from '@brxsys/ui-kit'
import { useEffect, useState, useSyncExternalStore } from 'react'
import { settingsApi, type Choice, type Effort, type Level, type LevelSettings } from './api'
import { choiceOf, createSettingsModel, offered, type SettingsModel, type State } from './model'
import './settings.css'

const LEVELS: Record<Level, { title: string; description: string }> = {
  fast: { title: 'Fast', description: 'Writes most UIs. You wait for them in the chat, so a quick model suits it best.' },
  capable: {
    title: 'Capable',
    description: 'Writes the complex ones, such as a visualization with several linked parts. The agent asks for it.',
  },
}

const EFFORTS: Record<Effort, string> = { low: 'Low', medium: 'Medium', high: 'High', xhigh: 'Extra high', max: 'Max' }

const count = (number: number) => number.toLocaleString('en-US')
const sentence = (text: string) => `${text.charAt(0).toUpperCase()}${text.slice(1)}.`

/** The settings page (`/settings`), which the system shows in the package's settings. */
export function SettingsPage() {
  const [model] = useState(() => createSettingsModel(settingsApi))
  const state = useSyncExternalStore(model.subscribe, model.getState)
  useEffect(() => model.follow(), [model])

  const { settings, loadError } = state
  const told = settings?.levels.map(({ problem }) => problem) ?? []
  const silent = settings?.providers.flatMap(({ problem }) => (problem === null || told.includes(problem) ? [] : problem))
  return (
    <main className="settings">
      <p className="settings-intro">
        A model writes the UIs that the agent shows in its chat. What you choose here is for everyone and applies to the
        next UI. Those already made stay as they are.
      </p>
      {loadError !== null && (
        <Banner
          title="Couldn’t load the settings"
          actions={
            <Button size="sm" onClick={() => void model.load()}>
              Try again
            </Button>
          }
        >
          {sentence(loadError)}
        </Banner>
      )}
      {!settings && loadError === null && <p role="status">Loading…</p>}
      {silent !== undefined && silent.length > 0 && (
        <Banner tone="peach" title="Some models are missing here">
          {silent.map(sentence).join(' ')}
        </Banner>
      )}
      {settings?.levels.map((level) => (
        <LevelCard key={level.level} state={state} level={level} model={model} />
      ))}
    </main>
  )
}

function LevelCard({ state, level, model }: { state: State; level: LevelSettings; model: SettingsModel }) {
  const { title, description } = LEVELS[level.level]
  const saveError = state.saveErrors[level.level]
  // What's known of a level is of its saved choice.
  const saving = level.level in state.saving
  const { uis, input_tokens: read, output_tokens: written } = level.usage
  return (
    <Card aria-label={title}>
      <CardHeader title={title} description={description} />
      <div className="settings-level">
        {!saving && level.problem !== null && (
          <Banner title={`${title} UIs can’t be made now`}>
            {level.chosen && `${level.chosen.name} is chosen, but it can’t be used. `}
            {sentence(level.problem)}
            {level.chosen && ' Choose another model, or it works again once this one is back.'}
          </Banner>
        )}
        {!saving && level.uses?.stands_in && (
          <Banner tone="peach" title={`${level.preferred} isn’t there now`}>
            {level.uses.name} from {level.uses.provider} is used instead.
          </Banner>
        )}
        <ModelFields state={state} level={level} model={model} />
        {saveError !== undefined && <Banner title="The change wasn’t saved">{sentence(saveError)}</Banner>}
        <div className="settings-usage">
          <Stat label="UIs written" value={count(uis)} />
          <Stat label="Tokens read" value={count(read)} />
          <Stat label="Tokens written" value={count(written)} />
        </div>
        <p className="settings-note">In the last 30 days, for everyone. Corrections and fixes count too.</p>
      </div>
    </Card>
  )
}

const DEFAULT = ''
const keyOf = (choice: Pick<Choice, 'provider' | 'model'> | null) =>
  choice ? JSON.stringify([choice.provider, choice.model]) : DEFAULT

function ModelFields({ state, level, model }: { state: State; level: LevelSettings; model: SettingsModel }) {
  const providers = state.settings?.providers ?? []
  const choice = choiceOf(state, level)
  const found = offered(providers, choice)
  /** The saved one, when it isn't there now. */
  const missing = level.chosen && !offered(providers, level.chosen) ? level.chosen : null
  const { title } = LEVELS[level.level]

  const pick = (key: string) => {
    if (key === DEFAULT) return model.chooseModel(level.level, null)
    const [provider, id] = JSON.parse(key) as [string, string]
    model.chooseModel(level.level, { provider, model: id })
  }

  return (
    <div className="settings-fields">
      <Field label="Model" hint={modelHint(state, level)}>
        <Select aria-label={`Model for ${title}`} value={keyOf(choice)} onChange={(event) => pick(event.target.value)}>
          <option value={DEFAULT}>{`Default (${level.preferred})`}</option>
          {missing && <option value={keyOf(missing)}>{`${missing.name} (not there now)`}</option>}
          {providers
            .filter(({ models }) => models.length > 0)
            .map(({ id, name, dev, models }) => (
              <optgroup key={id} label={dev ? `${name} (Dev)` : name}>
                {models.map((model) => (
                  <option key={model.id} value={keyOf({ provider: id, model: model.id })} title={model.hint ?? undefined}>
                    {model.name}
                  </option>
                ))}
              </optgroup>
            ))}
        </Select>
      </Field>
      {choice && found && found.model.efforts.length > 0 && (
        <Field label="Effort" hint="A higher one takes longer and uses more tokens.">
          <Select
            aria-label={`Effort for ${title}`}
            value={choice.effort && found.model.efforts.includes(choice.effort) ? choice.effort : DEFAULT}
            onChange={(event) => model.chooseEffort(level.level, (event.target.value || null) as Effort | null)}
          >
            <option value={DEFAULT}>
              {found.model.default_effort
                ? `The model’s default (${EFFORTS[found.model.default_effort]})`
                : 'The model’s default'}
            </option>
            {found.model.efforts.map((effort) => (
              <option key={effort} value={effort}>
                {EFFORTS[effort]}
              </option>
            ))}
          </Select>
        </Field>
      )}
    </div>
  )
}

/** Where the model is from, and for the default one the effort, which can't be chosen then. */
function modelHint(state: State, { level, chosen, uses }: LevelSettings): string | undefined {
  if (level in state.saving) return 'Saving…'
  if (!uses || uses.stands_in) return undefined
  if (chosen || !uses.effort) return `From ${uses.provider}.`
  return `From ${uses.provider}, at ${EFFORTS[uses.effort].toLowerCase()} effort.`
}
