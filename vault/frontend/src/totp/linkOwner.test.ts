import { expect, it } from 'vitest'
import { linkOwner } from './linkOwner'

const KEY = 'JBSWY3DPEHPK3PXP'

it('reads the issuer and the account from a link', () => {
  for (const [link, issuer, account] of [
    [`otpauth://totp/Example:bot@example.com?secret=${KEY}&issuer=Example`, 'Example', 'bot@example.com'],
    [`otpauth://totp/My%20Example%3A%20bot?secret=${KEY}`, 'My Example', 'bot'],
    [`OTPAUTH://TOTP/bot?issuer=My+Example&secret=${KEY}`, 'My Example', 'bot'],
    [`otpauth://totp/Old:bot?secret=${KEY}&issuer=New`, 'New', 'bot'],
    [`otpauth://totp/Example:team:bot?secret=${KEY}&issuer=`, 'Example', 'team:bot'],
    [`otpauth://totp/bot?secret=${KEY}`, '', 'bot'],
    [`otpauth://totp/Example:?secret=${KEY}`, 'Example', ''],
    [`otpauth://totp?secret=${KEY}`, '', ''],
    [`otpauth://totp/100%25%?secret=${KEY}`, '', '100%25%'],
  ]) {
    expect(linkOwner(link), link).toEqual({ issuer, account })
  }
})
