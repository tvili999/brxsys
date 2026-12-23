import type { Tone } from '@brxsys/ui-kit'
import type { Environment, Status } from './setup'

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

/** How a status shows, as on the Environments page: a running environment that can't run commands
 * yet is still starting. */
export function statusOf(environment: Environment): { label: string; tone: Tone } {
  if (environment.status === 'running' && !environment.ready) return { label: 'Starting', tone: 'blue' }
  return STATUS[environment.status] ?? STATUS.unknown
}
