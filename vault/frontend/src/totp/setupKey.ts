export type SetupKeyProblem = 'not-a-key' | 'counter-based' | 'google-export' | 'steam' | 'unsupported-code'

const MESSAGES: Record<SetupKeyProblem, string> = {
  'not-a-key': 'This isn’t a valid setup key: it has only the letters A to Z and the digits 2 to 7',
  'counter-based': 'Counter-based codes aren’t supported, only time-based ones',
  'google-export': 'Exports of Google Authenticator aren’t supported: use the setup key the service gave',
  steam: 'Steam’s codes aren’t supported',
  'unsupported-code': 'This link asks for codes of a length, period or algorithm that isn’t supported',
}

const ALGORITHMS = ['SHA1', 'SHA256', 'SHA512']
const DIGITS = { default: 6, min: 6, max: 8 }
const PERIOD_SECONDS = { default: 30, min: 5, max: 300 }
const BASE32 = /^[A-Z2-7]+$/
const LENGTHS_NO_BYTES_ENCODE_TO = [1, 3, 6]

export function setupKeyError(entered: string): string | null {
  if (entered.trim() === '') return 'Enter a setup key or an otpauth:// link'
  const problem = setupKeyProblem(entered)
  return problem && MESSAGES[problem]
}

export function setupKeyProblem(entered: string): SetupKeyProblem | null {
  const text = entered.trim()
  if (/^otpauth-migration:/i.test(text)) return 'google-export'
  if (/^steam:/i.test(text)) return 'steam'
  const link = /^otpauth:\/\/([^/?]*)\/?([^?]*)\??(.*)$/i.exec(text)
  if (!link) return isBase32(text) ? null : 'not-a-key'
  const [, type, label, query] = link
  return linkProblem(type.toLowerCase(), label, new URLSearchParams(query))
}

function linkProblem(type: string, label: string, params: URLSearchParams): SetupKeyProblem | null {
  if (type === 'hotp') return 'counter-based'
  if (type !== 'totp') return 'not-a-key'
  if (params.get('issuer')?.toLowerCase() === 'steam' || /^steam(:|%3a)/i.test(label)) return 'steam'
  if (!isBase32(params.get('secret') ?? '')) return 'not-a-key'
  const isSupported =
    ALGORITHMS.includes((params.get('algorithm') ?? 'SHA1').toUpperCase()) &&
    isWithin(DIGITS, params.get('digits')) &&
    isWithin(PERIOD_SECONDS, params.get('period'))
  return isSupported ? null : 'unsupported-code'
}

function isWithin(range: { default: number; min: number; max: number }, param: string | null): boolean {
  const value = param === null ? range.default : Number(param)
  return Number.isInteger(value) && value >= range.min && value <= range.max
}

function isBase32(text: string): boolean {
  const key = text.replace(/[\s-]/g, '').replace(/=+$/, '').toUpperCase()
  return BASE32.test(key) && !LENGTHS_NO_BYTES_ENCODE_TO.includes(key.length % 8)
}
