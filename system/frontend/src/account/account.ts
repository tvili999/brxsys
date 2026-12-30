import { ApiError } from '../api'
import type { IdentityProvider } from '../login/loginOptions'
import { SYSTEM_UNREACHABLE } from '../login/providerFailure'
import { CALLBACK_PATH } from '../login/providerReturn'

export type DisconnectLock = 'no_password' | 'password_login_off'

export type Connection = {
  accountName: string
  connectedAt: string
  disconnectLock: DisconnectLock | null
}

export type Account = {
  username: string
  provider: IdentityProvider | null
  connection: Connection | null
  passwordLoginOffWaitsFor: string | null
}

export function disconnectLockText(lock: DisconnectLock, providerName: string): string {
  switch (lock) {
    case 'no_password':
      return `You can't disconnect it: you have no password, so ${providerName} is your only way to sign in.`
    case 'password_login_off':
      return `You can't disconnect it while password login is off: you could no longer sign in. Password login is turned on again on the server.`
  }
}

export function accountErrorText(err: unknown): string {
  if (err instanceof ApiError && err.status < 500) return err.message
  const { title, nextStep } = SYSTEM_UNREACHABLE
  return `${title}. ${nextStep}`
}

export function returnAddress(origin: string): string {
  return `${origin}${CALLBACK_PATH}`
}

export type AccountAnswer = {
  username: string
  provider: IdentityProvider | null
  connection: {
    account_name: string
    connected_at: string
    disconnect_lock: DisconnectLock | null
  } | null
  password_login_off_waits_for: string | null
}

export function accountFrom({
  username,
  provider,
  connection,
  password_login_off_waits_for,
}: AccountAnswer): Account {
  return {
    username,
    provider,
    connection: connection && {
      accountName: connection.account_name,
      connectedAt: connection.connected_at,
      disconnectLock: connection.disconnect_lock,
    },
    passwordLoginOffWaitsFor: password_login_off_waits_for,
  }
}
