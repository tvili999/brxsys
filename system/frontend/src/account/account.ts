import type { IdentityProvider } from '../login/loginOptions'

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
}

export function disconnectLockText(lock: DisconnectLock, providerName: string): string {
  switch (lock) {
    case 'no_password':
      return `You can't disconnect it: you have no password, so ${providerName} is your only way to sign in.`
    case 'password_login_off':
      return `You can't disconnect it while password login is off: the admin could no longer sign in. Password login is turned on again on the server.`
  }
}

export function returnAddress(origin: string): string {
  return `${origin}/login/callback`
}
