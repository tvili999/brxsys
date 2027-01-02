import { session } from '../session'

export type Level = 'fast' | 'capable'
export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max'

/** A model of a provider, with an effort or its own default one (null). */
export type Choice = { provider: string; model: string; effort: Effort | null }

export type Model = { id: string; name: string; hint: string | null; efforts: Effort[]; default_effort: Effort | null }

/** `problem` is why its models aren't known. */
export type Provider = { id: string; name: string; dev: boolean; models: Model[]; problem: string | null }

export type LevelSettings = {
  level: Level
  /** The name of the model it uses by default. */
  preferred: string
  /** What the user chose, or null for the default. `name` is the model's. */
  chosen: (Choice & { name: string }) | null
  /** The model of the next UI. It stands in when the default one isn't there. */
  uses: { provider: string; name: string; effort: Effort | null; stands_in: boolean } | null
  /** Why there's none. */
  problem: string | null
  /** Of the last 30 days. */
  usage: { uis: number; input_tokens: number; output_tokens: number }
}

/** The settings as the backend has them (see `settings.rs`). */
export type Settings = { levels: LevelSettings[]; providers: Provider[] }

export type SettingsApi = {
  load: () => Promise<Settings>
  /** Null goes back to the default. */
  choose: (level: Level, choice: Choice | null) => Promise<void>
}

async function call(path: string, init?: RequestInit): Promise<Response> {
  const response = await session.fetch(`api/settings${path}`, init)
  if (response.ok) return response
  const body = (await response.json().catch(() => null)) as { error?: string } | null
  throw new Error(body?.error ?? `error ${response.status}`)
}

export const settingsApi: SettingsApi = {
  load: async () => (await (await call('')).json()) as Settings,
  choose: async (level, choice) => {
    const headers = { 'content-type': 'application/json' }
    await call(`/${level}`, choice ? { method: 'PUT', headers, body: JSON.stringify(choice) } : { method: 'DELETE' })
  },
}
