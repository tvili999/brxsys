import type { Tone } from '@brxsys/ui-kit'
import { api } from './api'

// What the backend's `GET api/environments` answers (see the backend's `registry.rs`, and the
// provider API crate for the environments' own fields).

export type Status =
  | 'creating'
  | 'starting'
  | 'running'
  | 'stopping'
  | 'stopped'
  | 'error'
  | 'unavailable'
  | 'unknown'

export type Capabilities = {
  terminal: boolean
  desktop: boolean
  create_delete: boolean
  start_stop: boolean
  snapshots: boolean
  resources: boolean
}

export type Provider = {
  /** Its package (or tunnel). */
  package: string
  name: string
  /** Its create iframe's path in its package, when it makes environments. */
  create_url?: string
  /** Why it can't be reached, when it can't. */
  error?: string
}

export type Environment = {
  name: string
  /** Its provider's package. */
  provider: string
  provider_name: string
  status: Status
  reason?: string
  ready: boolean
  details?: string[]
  capabilities: Capabilities
  /** Its detail iframe's path in the provider's package. */
  detail_url: string
  /** A page in the provider's package with only its screen, for other packages to embed; only
   * with a desktop. */
  screen_url?: string
  /** Set when another provider has the name: this one isn't used, with why. */
  conflict?: string
}

export type Snapshot = {
  providers: Provider[]
  environments: Environment[]
  /** Why the providers couldn't be listed at all. */
  error?: string
}

export const loadSnapshot = () => api<Snapshot>('environments')

/** A provider as people tell it apart: two may have the same name, never the same package. */
export function providerLabel(name: string, pkg: string) {
  return name === pkg ? pkg : `${name} (${pkg})`
}

/** An environment's page: by name, and by provider for one whose name another provider has. */
export function environmentRoute(environment: Environment) {
  const name = `/environments/${encodeURIComponent(environment.name)}`
  return environment.conflict ? `${name}?provider=${encodeURIComponent(environment.provider)}` : name
}

const STATUS: Record<Status, { label: string; tone: Tone }> = {
  creating: { label: 'Creating', tone: 'blue' },
  starting: { label: 'Starting', tone: 'blue' },
  running: { label: 'Running', tone: 'green' },
  stopping: { label: 'Stopping', tone: 'blue' },
  stopped: { label: 'Stopped', tone: 'neutral' },
  error: { label: 'Error', tone: 'rose' },
  unavailable: { label: 'Unavailable', tone: 'rose' },
  unknown: { label: 'Unknown', tone: 'neutral' },
}

/** How a status shows: a running environment that can't run commands yet is still starting. */
export function statusOf(environment: Environment): { label: string; tone: Tone } {
  if (environment.status === 'running' && !environment.ready) return { label: 'Starting', tone: 'blue' }
  return STATUS[environment.status] ?? STATUS.unknown
}
