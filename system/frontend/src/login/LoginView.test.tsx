import '../testing/browserGlobals'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import type { LoginOptions } from './loginOptions'
import { LoginView } from './LoginView'
import type { LoginViewModel } from './useLogin'

const AUTHENTIK = { name: 'Authentik' }

const idle: LoginViewModel = {
  username: '',
  setUsername: () => {},
  password: '',
  setPassword: () => {},
  passwordError: null,
  providerFailure: null,
  waitingFor: null,
  submitPassword: async () => {},
  continueWithProvider: async () => {},
}

function shown(options: LoginOptions, login: Partial<LoginViewModel> = {}) {
  const html = renderToStaticMarkup(<LoginView login={{ ...idle, ...login }} options={options} />)
  const buttons = [...html.matchAll(/<button([^>]*)>(.*?)<\/button>/g)].map(([, attributes, content]) => ({
    text: content.replace(/<[^>]*>/g, ''),
    main: attributes.includes('bx-button--primary'),
    disabled: attributes.includes('disabled'),
  }))
  return { html, buttons }
}

describe('LoginView', () => {
  it("has the provider's button as the main one, above the password", () => {
    const { html, buttons } = shown({ passwordLogin: true, provider: AUTHENTIK })
    expect(buttons).toEqual([
      { text: 'Continue with Authentik', main: true, disabled: false },
      { text: 'Sign in', main: false, disabled: false },
    ])
    expect(html).toContain('login-divider')
  })

  it("has only the provider's button when password login is off", () => {
    const { html, buttons } = shown({ passwordLogin: false, provider: AUTHENTIK })
    expect(buttons.map(({ text }) => text)).toEqual(['Continue with Authentik'])
    expect(html).not.toContain('<input')
    expect(html).not.toContain('login-divider')
  })

  it('has only the password, as the main button, without a provider', () => {
    const { html, buttons } = shown({ passwordLogin: true, provider: null })
    expect(buttons).toEqual([{ text: 'Sign in', main: true, disabled: false }])
    expect(html).not.toContain('login-divider')
  })

  it('takes no other login while the provider is being opened', () => {
    const { buttons } = shown(
      { passwordLogin: true, provider: AUTHENTIK },
      { waitingFor: 'provider' },
    )
    expect(buttons).toEqual([
      { text: 'Opening Authentik…', main: true, disabled: true },
      { text: 'Sign in', main: false, disabled: true },
    ])
  })

  it('shows why the provider login failed, and still lets it be tried again', () => {
    const { html, buttons } = shown(
      { passwordLogin: true, provider: AUTHENTIK },
      { providerFailure: 'cancelled' },
    )
    expect(html).toContain('Sign-in cancelled')
    expect(buttons[0]).toEqual({ text: 'Continue with Authentik', main: true, disabled: false })
  })
})
