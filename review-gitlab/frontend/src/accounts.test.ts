import { describe, expect, it } from 'vitest'
import { expiry, isOtherAddress, newTokenPage, readQuery, shortAddress } from './accounts'

describe('addresses', () => {
  it('are said without the scheme', () => {
    expect(shortAddress('https://gitlab.example.com/')).toBe('gitlab.example.com')
    expect(shortAddress('https://example.com/gitlab/')).toBe('example.com/gitlab')
  })

  it('lead to the page for a token, also under a path', () => {
    expect(newTokenPage('https://example.com/gitlab/')).toBe(
      'https://example.com/gitlab/-/user_settings/personal_access_tokens?name=brxsys&scopes=api',
    )
  })

  it('are the same however they’re typed', () => {
    const address = 'https://gitlab.example.com/'
    for (const same of [address, ' https://GitLab.example.com', 'https://gitlab.example.com:443//']) {
      expect(isOtherAddress(same, address), same).toBe(false)
    }
    for (const other of ['', 'https://gitlab.example.org', 'http://gitlab.example.com', `${address}inner`, 'https://gitlab.example.com:8443']) {
      expect(isOtherAddress(other, address), other).toBe(true)
    }
  })
})

describe('the connect page', () => {
  it('says what’s wrong with the token there was', () => {
    expect(readQuery('?server=3')).toEqual({ server: 3, why: null })
    expect(readQuery('?server=3&why=expired').why).toBe('Your token has expired.')
    expect(readQuery('?server=3&why=<b>').why).toBeNull()
    expect(readQuery('?why=constructor')).toEqual({ server: 0, why: null })
  })
})

describe('when a token expires', () => {
  const now = new Date('2027-02-20T12:00:00Z')
  it('is said, and marked when it’s soon', () => {
    expect(expiry('2027-06-01', now)).toEqual({ text: 'Its token expires on 1 June 2027', soon: false })
    expect(expiry('2027-03-01', now)).toEqual({ text: 'Its token expires on 1 March 2027', soon: true })
    expect(expiry('2027-02-20', now)).toEqual({ text: 'Its token expired on 20 February 2027', soon: true })
    expect(expiry(null, now).soon).toBe(false)
    expect(expiry('someday', now).text).toBe('Its token expires on someday')
  })
})
