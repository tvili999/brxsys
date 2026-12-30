import { expect, it } from 'vitest'
import { setupKeyProblem } from './setupKey'

const KEY = 'JBSWY3DPEHPK3PXP'
const link = (query: string, type = 'totp', label = 'Example:bot') => `otpauth://${type}/${label}?${query}`

it('takes a key however it is written', () => {
  for (const key of [KEY, KEY.toLowerCase(), 'jbsw y3dp ehpk 3pxp', 'JBSW-Y3DP-EHPK-3PXP', ` ${KEY}\n`, 'MZXW6===']) {
    expect(setupKeyProblem(key), key).toBeNull()
  }
})

it('takes a link for a time-based code', () => {
  for (const good of [
    link(`secret=${KEY}`),
    link(`secret=${KEY.toLowerCase()}&issuer=Example&algorithm=sha256&digits=8&period=60`),
    `OTPAUTH://TOTP/Example?secret=${KEY}`,
    link(`secret=${KEY}&digits=6&period=5`),
    link(`secret=${KEY}&digits=7&period=300`),
  ]) {
    expect(setupKeyProblem(good), good).toBeNull()
  }
})

it('says when it is not a key', () => {
  for (const bad of ['492 039', 'not a key!', 'JBSWY3DP0', 'ABC', '===', 'https://example.com', link('issuer=Example'), link('secret='), link(`secret=${KEY}`, 'other')]) {
    expect(setupKeyProblem(bad), bad).toBe('not-a-key')
  }
})

it('tells apart what the vault does not support', () => {
  expect(setupKeyProblem(link(`secret=${KEY}&counter=0`, 'hotp'))).toBe('counter-based')
  expect(setupKeyProblem('otpauth-migration://offline?data=CjEKCg')).toBe('google-export')
  expect(setupKeyProblem(`steam://${KEY}`)).toBe('steam')
  expect(setupKeyProblem(link(`secret=${KEY}&issuer=Steam`))).toBe('steam')
  expect(setupKeyProblem(link(`secret=${KEY}`, 'totp', 'Steam%3Abot'))).toBe('steam')
  for (const query of ['algorithm=MD5', 'digits=5', 'digits=9', 'digits=x', 'period=4', 'period=301', 'period=']) {
    expect(setupKeyProblem(link(`secret=${KEY}&${query}`)), query).toBe('unsupported-code')
  }
})
