import { api, request } from './api'

/** What the backend's `GET api/setup` answers: the packages the page works with, as installed. */
export type Setup = {
  /** The agent's package; null when it isn't installed. */
  agent: string | null
  /** The environments' core package; null when it isn't installed. */
  environment: string | null
  /** Why the packages couldn't be looked up. */
  error?: string
}

export const loadSetup = () => api<Setup>('setup')

// What the environments' core answers at `api/environments` (see its `environments.ts`), as far as
// this page needs it.

export type Status =
  | 'creating'
  | 'starting'
  | 'running'
  | 'stopping'
  | 'stopped'
  | 'error'
  | 'unavailable'
  | 'unknown'

export type Environment = {
  name: string
  /** Its provider's package. */
  provider: string
  provider_name: string
  status: Status
  reason?: string
  ready: boolean
  details?: string[]
  capabilities: { desktop: boolean }
  /** A page in the provider's package with only its screen; only with a desktop. */
  screen_url?: string
  /** Set when another provider has the name: this one isn't used. */
  conflict?: string
}

export type Snapshot = {
  environments: Environment[]
  /** Why the providers couldn't be listed at all. */
  error?: string
}

/** The environments with a desktop, from the environments' core package. Those whose name another
 * provider has (and so aren't used) are left out. */
export async function loadDesktops(core: string): Promise<{ desktops: Environment[]; error?: string }> {
  const snapshot = await request<Snapshot>(`/pkg/${encodeURIComponent(core)}/api/environments`)
  const desktops = snapshot.environments.filter(
    (environment) => environment.screen_url && environment.capabilities.desktop && !environment.conflict,
  )
  return { desktops, error: snapshot.error }
}

/** An environment's page in the environments' core, in the shell. */
export function environmentPage(core: string, name?: string) {
  const base = `/pages/${encodeURIComponent(core)}/`
  return name ? `${base}environments/${encodeURIComponent(name)}` : base
}

/** A session on the watch page, as the backend lists them. */
export type Session = {
  /** The agent's id. */
  id: number
  created_at: string
  running: boolean
  waiting: boolean
}

export const loadSessions = (environment: string) =>
  api<Session[]>(`environments/${encodeURIComponent(environment)}/sessions`)

export const startSession = (environment: string) =>
  api<Session>(`environments/${encodeURIComponent(environment)}/sessions`, { method: 'POST' })
