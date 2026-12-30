import type { LoginOptions } from '../login/loginOptions'
import type { ProviderFailure } from '../login/providerFailure'

export const SAMPLE_PROVIDER = { name: 'Authentik' }

export type LoginPreviewState = {
  kind: 'login'
  id: string
  label: string
  options: LoginOptions
  stopsAt?: 'opening' | 'returning'
  providerFailure?: ProviderFailure
  refusesPassword?: boolean
}

export type PreviewState = LoginPreviewState

const BOTH: LoginOptions = { passwordLogin: true, provider: SAMPLE_PROVIDER }
const PROVIDER_ONLY: LoginOptions = { passwordLogin: false, provider: SAMPLE_PROVIDER }
const PASSWORD_ONLY: LoginOptions = { passwordLogin: true, provider: null }

const LOGIN_STATES: LoginPreviewState[] = [
  { kind: 'login', id: 'both', label: 'Provider and password', options: BOTH },
  { kind: 'login', id: 'provider-only', label: 'Password login is off', options: PROVIDER_ONLY },
  { kind: 'login', id: 'password-only', label: 'No provider', options: PASSWORD_ONLY },
  {
    kind: 'login',
    id: 'wrong-password',
    label: 'Every password is wrong',
    options: BOTH,
    refusesPassword: true,
  },
  {
    kind: 'login',
    id: 'opening',
    label: 'Waiting: opening the provider',
    options: BOTH,
    stopsAt: 'opening',
  },
  {
    kind: 'login',
    id: 'returning',
    label: 'Waiting: on the way back',
    options: BOTH,
    stopsAt: 'returning',
  },
  {
    kind: 'login',
    id: 'unreachable',
    label: "Provider can't be reached",
    options: BOTH,
    providerFailure: 'unreachable',
  },
  {
    kind: 'login',
    id: 'unreachable-provider-only',
    label: "Provider can't be reached, password login is off",
    options: PROVIDER_ONLY,
    providerFailure: 'unreachable',
  },
  {
    kind: 'login',
    id: 'expired',
    label: 'Too late, or another browser',
    options: BOTH,
    providerFailure: 'expired',
  },
  {
    kind: 'login',
    id: 'cancelled',
    label: 'Cancelled',
    options: BOTH,
    providerFailure: 'cancelled',
  },
  {
    kind: 'login',
    id: 'not-in-group',
    label: 'Not in the group',
    options: BOTH,
    providerFailure: 'not_in_group',
  },
  {
    kind: 'login',
    id: 'admin-not-connected',
    label: "Admin's account isn't connected",
    options: BOTH,
    providerFailure: 'admin_not_connected',
  },
]

export const PREVIEW_GROUPS: { label: string; states: PreviewState[] }[] = [
  { label: 'Login page', states: LOGIN_STATES },
]

const ALL_STATES = PREVIEW_GROUPS.flatMap(({ states }) => states)

export function previewStateOf(search: string): PreviewState {
  const id = new URLSearchParams(search).get('state')
  return ALL_STATES.find((state) => state.id === id) ?? ALL_STATES[0]
}

export function stepFrom(state: PreviewState, steps: 1 | -1): PreviewState {
  const next = ALL_STATES.indexOf(state) + steps
  return ALL_STATES[(next + ALL_STATES.length) % ALL_STATES.length]
}
