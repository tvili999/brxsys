import { describe, expect, it } from 'vitest'
import { loginOptionsFrom } from './loginOptions'

describe('loginOptionsFrom', () => {
  it('reads whether there is a password login next to the provider', () => {
    const provider = { name: 'Authentik' }
    for (const passwordLogin of [true, false]) {
      expect(loginOptionsFrom({ password_login: passwordLogin, provider })).toEqual({
        passwordLogin,
        provider,
      })
    }
  })
})
