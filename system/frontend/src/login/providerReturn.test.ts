import { describe, expect, it } from 'vitest'
import { failureIn, providerReturnIn, withFailure, withoutFailure } from './providerReturn'

describe('providerReturnIn', () => {
  it('reads the code and the state', () => {
    expect(providerReturnIn('?code=a%2Bb&state=s')).toEqual({ answer: { code: 'a+b', state: 's' } })
  })

  it('tells a cancelled login from another error', () => {
    expect(providerReturnIn('?error=access_denied&state=s')).toEqual({ failure: 'cancelled' })
    expect(providerReturnIn('?error=server_error&state=s')).toEqual({ failure: 'invalid_answer' })
  })

  it("can't finish without the code, as after a reload", () => {
    expect(providerReturnIn('')).toEqual({ failure: 'expired' })
    expect(providerReturnIn('?code=a')).toEqual({ failure: 'expired' })
  })
})

describe('the failure in the address', () => {
  it('is passed on and taken out again', () => {
    const url = withFailure('/settings/account', 'not_in_group')
    expect(failureIn(url)).toBe('not_in_group')
    expect(withoutFailure(url)).toBe('/settings/account')
    expect(withoutFailure('/?a=1&login_failure=expired#b')).toBe('/?a=1#b')
  })

  it('is only one that we know', () => {
    expect(failureIn('/?login_failure=<b>hi</b>')).toBeNull()
    expect(failureIn('/')).toBeNull()
  })
})
