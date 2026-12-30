import '../testing/browserGlobals'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { returnAddress, type Account, type DisconnectLock } from './account'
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

function shown(account: Account) {
  const html = renderToStaticMarkup(
    <AccountView
      account={account}
      connection={idle}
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

  it("keeps the admin's account while password login is off, and says why", () => {
    const { page, disconnect } = shown(connected('password_login_off'))
    expect(disconnect).toEqual({ disabled: true })
    expect(page).toContain('while password login is off')
  })
})
