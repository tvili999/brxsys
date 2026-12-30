import { describe, expect, it } from 'vitest'
import { ApiError } from '../api'
import { failureOf, providerFailureText } from './providerFailure'

const withPassword = { providerName: 'Authentik', passwordInstead: true }
const withoutPassword = { providerName: 'Authentik', passwordInstead: false }

describe('providerFailureText', () => {
  it('offers the password when the provider is down and password login is on', () => {
    expect(providerFailureText('unreachable', withPassword)).toEqual({
      title: "Authentik can't be reached",
      nextStep: 'Try again in a moment, or sign in with your password.',
    })
  })

  it("doesn't mention the password when password login is off", () => {
    expect(providerFailureText('unreachable', withoutPassword).nextStep).toBe(
      'Try again in a moment. If it keeps happening, check that Authentik is running.',
    )
  })

  it('names the reasons why a sign-in under way is not found', () => {
    const { nextStep } = providerFailureText('expired', withPassword)
    expect(nextStep).toContain('took too long')
    expect(nextStep).toContain('interrupted')
    expect(nextStep).toContain('another browser')
    expect(nextStep).toContain('Start again')
  })

  it('sends someone outside the group to whoever manages the provider', () => {
    expect(providerFailureText('not_in_group', withPassword).nextStep).toContain(
      'Ask whoever manages Authentik to add it',
    )
  })

  it("doesn't send an account that isn't connected to a password login that is off", () => {
    expect(providerFailureText('not_connected', withPassword).nextStep).toContain(
      'Sign in with your password',
    )
    const { nextStep } = providerFailureText('not_connected', withoutPassword)
    expect(nextStep).toContain('password login is off')
    expect(nextStep).not.toContain('Sign in with your password')
  })

  it('says where the admin connects the account', () => {
    expect(providerFailureText('admin_not_connected', withPassword).nextStep).toContain(
      'connects Authentik in Settings > Account',
    )
  })
})

describe('failureOf', () => {
  it('takes the failure that the system names', () => {
    expect(failureOf(new ApiError(409, 'refused', 'belongs_to_another_user'))).toBe(
      'belongs_to_another_user',
    )
  })

  it('says that the system is away for everything else', () => {
    expect(failureOf(new TypeError('Failed to fetch'))).toBe('system_unreachable')
    expect(failureOf(new ApiError(500, 'internal error'))).toBe('system_unreachable')
    expect(failureOf(new ApiError(400, 'refused', 'something_new'))).toBe('system_unreachable')
  })
})
