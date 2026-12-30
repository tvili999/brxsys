import type { IssuedCode } from '../api'

export type CodeState =
  | { status: 'loading' }
  | { status: 'failed'; error: unknown }
  | { status: 'current' | 'replacing'; code: string; secondsLeft: number; period: number }

export type CodeFeed = { resume: () => void; pause: () => void; retry: () => void }

const SECOND = 1_000
const RETRY_AFTER = 5 * SECOND

export function followCode(load: () => Promise<IssuedCode>, onState: (state: CodeState) => void): CodeFeed {
  let timer: ReturnType<typeof setTimeout> | undefined
  let latest: IssuedCode | null = null
  let newestRequest = 0
  let isLoading = false
  let isPaused = true

  const request = async () => {
    isLoading = true
    onState(latest ? { status: 'replacing', code: latest.code, secondsLeft: 0, period: latest.period } : { status: 'loading' })
    await ask()
  }

  // Also the retry by itself, which leaves the error where it is until there's a code.
  const ask = async () => {
    const number = ++newestRequest
    try {
      const issued = checked(await load())
      if (number !== newestRequest) return
      isLoading = false
      latest = issued
      startCountdown(issued)
    } catch (error) {
      if (number !== newestRequest) return
      isLoading = false
      latest = null
      onState({ status: 'failed', error })
      timer = setTimeout(() => void ask(), RETRY_AFTER)
    }
  }

  const startCountdown = ({ code, expires_in, period }: IssuedCode) => {
    const lifetime = Math.max(expires_in, 1) * SECOND
    const endsAt = Date.now() + lifetime
    const tick = () => {
      const left = endsAt - Date.now()
      const wasClockSetBack = left > lifetime
      if (left <= 0 || wasClockSetBack) {
        void request()
        return
      }
      onState({ status: 'current', code, secondsLeft: Math.ceil(left / SECOND), period })
      timer = setTimeout(tick, left % SECOND || SECOND)
    }
    tick()
  }

  return {
    resume: () => {
      if (!isPaused) return
      isPaused = false
      void request()
    },
    pause: () => {
      isPaused = true
      isLoading = false
      newestRequest++
      clearTimeout(timer)
    },
    retry: () => {
      if (isPaused || isLoading) return
      clearTimeout(timer)
      void request()
    },
  }
}

function checked(issued: IssuedCode): IssuedCode {
  const isComplete = typeof issued.code === 'string' && issued.expires_in >= 0 && issued.period > 0
  if (!isComplete) throw new Error('the vault’s answer has no code')
  return issued
}

export function inGroups(code: string): string {
  const half = Math.ceil(code.length / 2)
  return `${code.slice(0, half)} ${code.slice(half)}`
}
