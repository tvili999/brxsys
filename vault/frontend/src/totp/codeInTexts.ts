import { setupKeyProblem } from './setupKey'

export type FoundCode =
  | { found: 'code' | 'unsupported-code'; link: string }
  | { found: 'several-codes' | 'other-qr-code' | 'no-qr-code' }

const CODE_LINK = /^(otpauth|otpauth-migration|steam):/i

export function codeInTexts(texts: string[]): FoundCode {
  const links = [...new Set(texts.map((text) => text.trim()).filter((text) => CODE_LINK.test(text)))]
  const supported = links.filter((link) => setupKeyProblem(link) === null)
  if (supported.length > 1) return { found: 'several-codes' }
  if (supported.length === 1) return { found: 'code', link: supported[0] }
  if (links.length > 0) return { found: 'unsupported-code', link: links[0] }
  return { found: texts.length > 0 ? 'other-qr-code' : 'no-qr-code' }
}
