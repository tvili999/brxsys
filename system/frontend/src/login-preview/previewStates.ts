import type { Account, Connection } from '../account/account'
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

export type AccountPreviewState = {
  kind: 'account'
  id: string
  label: string
  account: Account
  serverFails?: boolean
}

export type PreviewState = LoginPreviewState | AccountPreviewState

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

export const SAMPLE_CONNECTION: Connection = {
  accountName: 'anna.smith',
  connectedAt: '2026-11-12T09:30:00Z',
  disconnectLock: null,
}

const NOT_CONNECTED: Account = { username: 'anna', provider: SAMPLE_PROVIDER, connection: null }
const CONNECTED: Account = { ...NOT_CONNECTED, connection: SAMPLE_CONNECTION }

const ACCOUNT_STATES: AccountPreviewState[] = [
  {
    kind: 'account',
    id: 'account-no-provider',
    label: 'No provider',
    account: { ...NOT_CONNECTED, provider: null },
  },
  {
    kind: 'account',
    id: 'account-not-connected',
    label: 'Not connected',
    account: NOT_CONNECTED,
  },
  { kind: 'account', id: 'account-connected', label: 'Connected', account: CONNECTED },
  {
    kind: 'account',
    id: 'account-no-password',
    label: 'Connected, user without a password',
    account: { ...CONNECTED, connection: { ...SAMPLE_CONNECTION, disconnectLock: 'no_password' } },
  },
  {
    kind: 'account',
    id: 'account-admin',
    label: 'Connected, admin with password login off',
    account: {
      ...CONNECTED,
      username: 'admin',
      connection: { ...SAMPLE_CONNECTION, disconnectLock: 'password_login_off' },
    },
  },
  {
    kind: 'account',
    id: 'account-connect-fails',
    label: 'Connecting fails',
    account: NOT_CONNECTED,
    serverFails: true,
  },
  {
    kind: 'account',
    id: 'account-disconnect-fails',
    label: 'Disconnecting fails',
    account: CONNECTED,
    serverFails: true,
  },
]

export const PREVIEW_GROUPS: { label: string; states: PreviewState[] }[] = [
  { label: 'Login page', states: LOGIN_STATES },
  { label: 'Settings > Account', states: ACCOUNT_STATES },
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
