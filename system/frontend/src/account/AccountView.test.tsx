import '../testing/browserGlobals'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { ApiError } from '../api'
import {
  accountErrorText,
  accountFrom,
  returnAddress,
  type Account,
  type DisconnectLock,
} from './account'
import { AccountView } from './AccountView'
import type { AccountConnectionViewModel } from './useAccountConnection'

const idle: AccountConnectionViewModel = {
  connecting: false,
  connectFailure: null,
  connect: async () => {},
  asking: false,
  askToDisconnect: () => {},
  keepConnected: () => {},
  disconnecting: false,
  disconnectError: null,
  confirmDisconnect: async () => {},
}

const notConnected: Account = {
  username: 'anna',
  provider: { name: 'Authentik' },
  connection: null,
  passwordLoginOffWaitsFor: null,
}

function connected(disconnectLock: DisconnectLock | null): Account {
  return {
    ...notConnected,
    connection: {
      accountName: 'anna.smith',
      connectedAt: new Date().toISOString(),
      disconnectLock,
    },
  }
}

function shown(account: Account, connection: Partial<AccountConnectionViewModel> = {}) {
  const html = renderToStaticMarkup(
    <AccountView
      account={account}
      connection={{ ...idle, ...connection }}
      returnAddress={returnAddress('https://brx.example.com')}
    />,
  )
  const page = html.replace(/<dialog.*<\/dialog>/, '')
  const disconnect = page.match(/<button([^>]*)>Disconnect…<\/button>/)
  return { page, disconnect: disconnect && { disabled: disconnect[1].includes('disabled') } }
}

describe('AccountView', () => {
  it("says that the provider is set on the server when there's none", () => {
    const { page } = shown({ ...notConnected, provider: null })
    expect(page).toContain('anna')
    expect(page).toContain('set on the server')
    expect(page).not.toContain('<button')
  })

  it('offers to connect, with the return address for the provider', () => {
    const { page, disconnect } = shown(notConnected)
    expect(page).toContain('Connect Authentik')
    expect(page).toContain('https://brx.example.com/login/callback')
    expect(disconnect).toBeNull()
  })

  it('shows the connected account, which can be disconnected', () => {
    const { page, disconnect } = shown(connected(null))
    expect(page).toContain('anna.smith')
    expect(page).toContain('Connected just now')
    expect(page).not.toContain('Connect Authentik')
    expect(disconnect).toEqual({ disabled: false })
  })

  it('keeps the account of a user without a password, and says why', () => {
    const { page, disconnect } = shown(connected('no_password'))
    expect(disconnect).toEqual({ disabled: true })
    expect(page).toContain('you have no password')
  })

  it('keeps a connected account while password login is off, and says why', () => {
    const { page, disconnect } = shown(connected('password_login_off'))
    expect(disconnect).toEqual({ disabled: true })
    expect(page).toContain('while password login is off')
  })

  it('says why password login still works although it is turned off', () => {
    const waiting = shown({ ...notConnected, passwordLoginOffWaitsFor: 'boss' }).page
    expect(waiting).toContain('Password login still works')
    expect(waiting).toContain('account (boss) is connected to Authentik')
    expect(shown(notConnected).page).not.toContain('Password login still works')
  })

  it('shows why connecting failed, also next to a connected account', () => {
    for (const account of [notConnected, connected(null)]) {
      const { page } = shown(account, { connectFailure: 'belongs_to_another_user' })
      expect(page).toContain('This account belongs to another user')
    }
  })
})

describe('accountErrorText', () => {
  it('says what the system refused', () => {
    expect(accountErrorText(new ApiError(409, 'you have no password'))).toBe('you have no password')
  })

  it("says that the system doesn't answer, instead of the browser's error", () => {
    for (const err of [new TypeError('Failed to fetch'), new ApiError(502, 'HTTP 502')]) {
      expect(accountErrorText(err)).toBe("This system doesn't answer. Try again in a moment.")
    }
  })
})

describe('accountFrom', () => {
  it('reads the answer of the system', () => {
    const connection = {
      account_name: 'anna.smith',
      connected_at: '2026-11-12T09:30:00Z',
      disconnect_lock: 'no_password' as const,
    }
    const provider = { name: 'Authentik' }
    const answer = { username: 'anna', provider, connection, password_login_off_waits_for: null }
    expect(accountFrom(answer).connection).toEqual({
      accountName: 'anna.smith',
      connectedAt: '2026-11-12T09:30:00Z',
      disconnectLock: 'no_password',
    })
    expect(accountFrom({ ...answer, connection: null })).toEqual(notConnected)
    expect(
      accountFrom({ ...answer, password_login_off_waits_for: 'boss' }).passwordLoginOffWaitsFor,
    ).toBe('boss')
  })
})
