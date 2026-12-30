import type { CodeSource } from '../useOneTimeCode'

export const SAMPLE_KEY = 'JBSWY3DPEHPK3PXP'

const CODES = ['492039', '118204', '730566', '005918']

type Sample = {
  codes?: string[]
  lifetime?: number
  delayMs?: number
  outageMs?: { from: number; until: number }
}

export function sampleSource({
  codes = CODES,
  lifetime = 30,
  delayMs = 400,
  outageMs = { from: 0, until: 0 },
}: Sample = {}): CodeSource {
  let firstAskedAt: number | undefined
  let given = 0

  const answer = async <T>(value: () => T): Promise<T> => {
    firstAskedAt ??= Date.now()
    const askedAfter = Date.now() - firstAskedAt
    await new Promise((resolve) => setTimeout(resolve, delayMs))
    if (askedAfter >= outageMs.from && askedAfter < outageMs.until) throw new Error('no connection (sample)')
    return value()
  }

  return {
    code: () => answer(() => ({ code: codes[given++ % codes.length], expires_in: lifetime, period: lifetime })),
    setupKey: () => answer(() => SAMPLE_KEY),
  }
}

const never = () => new Promise<never>(() => {})

export const SAMPLES: { name: string; source: CodeSource }[] = [
  { name: 'otp', source: sampleSource() },
  { name: 'otp-of-8-digits', source: sampleSource({ codes: ['49203918', '11820473'], lifetime: 60 }) },
  { name: 'switches-every-8-s', source: sampleSource({ lifetime: 8, delayMs: 1_500 }) },
  { name: 'loading', source: { code: never, setupKey: never } },
  { name: 'fails-for-5-s', source: sampleSource({ outageMs: { from: 0, until: 5_000 } }) },
  { name: 'fails-at-the-switch', source: sampleSource({ lifetime: 6, outageMs: { from: 3_000, until: 15_000 } }) },
]
