import { expect, it } from 'vitest'
import { codeInTexts } from './codeInTexts'

const LINK = 'otpauth://totp/Example:bot?secret=JBSWY3DPEHPK3PXP&issuer=Example'
const OTHER_LINK = 'otpauth://totp/Example:admin?secret=MZXW6YTBOI&issuer=Example'
const COUNTER_BASED = 'otpauth://hotp/Example:bot?secret=JBSWY3DPEHPK3PXP&counter=0'
const EXPORT = 'otpauth-migration://offline?data=CjEKCg'

it('takes the one-time code, whatever other QR codes are next to it', () => {
  expect(codeInTexts([LINK])).toEqual({ found: 'code', link: LINK })
  expect(codeInTexts(['https://example.com/app', LINK, 'WIFI:S:guests;;'])).toEqual({ found: 'code', link: LINK })
  expect(codeInTexts([COUNTER_BASED, LINK])).toEqual({ found: 'code', link: LINK })
  expect(codeInTexts([` ${LINK}\n`])).toEqual({ found: 'code', link: LINK })
})

it('does not choose between several one-time codes', () => {
  expect(codeInTexts([LINK, OTHER_LINK])).toEqual({ found: 'several-codes' })
  expect(codeInTexts([LINK, LINK])).toEqual({ found: 'code', link: LINK })
})

it('tells apart a code that is not supported, another QR code and none', () => {
  expect(codeInTexts(['https://example.com', EXPORT])).toEqual({ found: 'unsupported-code', link: EXPORT })
  expect(codeInTexts([COUNTER_BASED])).toEqual({ found: 'unsupported-code', link: COUNTER_BASED })
  expect(codeInTexts(['https://example.com'])).toEqual({ found: 'other-qr-code' })
  expect(codeInTexts(['WELCOME2'])).toEqual({ found: 'other-qr-code' })
  expect(codeInTexts([''])).toEqual({ found: 'other-qr-code' })
  expect(codeInTexts([])).toEqual({ found: 'no-qr-code' })
})
