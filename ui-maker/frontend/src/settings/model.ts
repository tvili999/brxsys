import type { Choice, Effort, Level, LevelSettings, Model, Provider, Settings, SettingsApi } from './api'

export type State = {
  /** Null until they're loaded. */
  settings: Settings | null
  loadError: string | null
  /** The choices on their way, by level. */
  saving: Partial<Record<Level, Choice | null>>
  /** Why the last change of a level failed. */
  saveErrors: Partial<Record<Level, string>>
}

/** The viewmodel of the settings page. Each change is saved at once. */
export type SettingsModel = {
  getState: () => State
  subscribe: (listener: () => void) => () => void
  /** Loads the settings, and again from time to time, as models come and go. Returns a function that stops it. */
  follow: () => () => void
  load: () => Promise<void>
  /** Null is the default. */
  chooseModel: (level: Level, model: { provider: string; model: string } | null) => void
  /** Null is the model's own default. */
  chooseEffort: (level: Level, effort: Effort | null) => void
}

const POLL_MS = 10_000

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** What's chosen for a level, also when it isn't saved yet. */
export function choiceOf({ saving }: State, { level, chosen }: LevelSettings): Choice | null {
  const choice = saving[level]
  return choice === undefined ? chosen : choice
}

/** The provider and the model of a choice, if they're there now. */
export function offered(providers: Provider[], choice: Choice | null): { provider: Provider; model: Model } | null {
  const provider = providers.find(({ id }) => id === choice?.provider)
  const model = provider?.models.find(({ id }) => id === choice?.model)
  return provider && model ? { provider, model } : null
}

export function createSettingsModel(api: SettingsApi): SettingsModel {
  const listeners = new Set<() => void>()
  let state: State = { settings: null, loadError: null, saving: {}, saveErrors: {} }
  /** What's asked for before a change or by an older question is old news. */
  let latest = 0
  const saves = { last: Promise.resolve(), waiting: 0 }

  const set = (changes: Partial<State>) => {
    state = { ...state, ...changes }
    listeners.forEach((listener) => listener())
  }

  const load = async () => {
    const mine = ++latest
    try {
      const settings = await api.load()
      if (mine === latest) set({ settings, loadError: null, saving: {} })
    } catch (err) {
      if (mine === latest) set({ loadError: messageOf(err) })
    }
  }

  /** Saves a choice after the ones before it, so the last one wins. */
  const save = (level: Level, choice: Choice | null) => {
    latest++
    const { [level]: _, ...saveErrors } = state.saveErrors
    set({ saving: { ...state.saving, [level]: choice }, saveErrors })
    saves.waiting++
    saves.last = saves.last.then(async () => {
      try {
        await api.choose(level, choice)
      } catch (err) {
        set({ saveErrors: { ...state.saveErrors, [level]: messageOf(err) } })
      }
      if (--saves.waiting === 0) await load()
    })
  }

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    follow() {
      void load()
      const timer = setInterval(() => saves.waiting === 0 && void load(), POLL_MS)
      return () => {
        clearInterval(timer)
        latest++
      }
    },
    load,
    chooseModel(level, chosen) {
      if (!chosen) return save(level, null)
      const found = offered(state.settings?.providers ?? [], { ...chosen, effort: null })
      if (found) save(level, { ...chosen, effort: found.model.efforts.includes('low') ? 'low' : null })
    },
    chooseEffort(level, effort) {
      const settings = state.settings?.levels.find((settings) => settings.level === level)
      const choice = settings && choiceOf(state, settings)
      if (choice) save(level, { provider: choice.provider, model: choice.model, effort })
    },
  }
}
