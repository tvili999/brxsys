export type IssuedCode = { code: string; expires_in: number; period: number }

export type CodeState =
  | { status: 'loading' }
  | { status: 'failed'; error: unknown }
  | { status: 'current' | 'replacing'; code: string; secondsLeft: number; period: number }

export type CodeFeed = { retry: () => void; stop: () => void }

const SECOND = 1_000

export function followCode(load: () => Promise<IssuedCode>, onState: (state: CodeState) => void): CodeFeed {
  let timer: ReturnType<typeof setTimeout> | undefined
  let isLoading = false
  let isStopped = false

  const request = async () => {
    isLoading = true
    try {
      const issued = await load()
      if (!isStopped) startCountdown(issued)
    } catch (error) {
      if (!isStopped) onState({ status: 'failed', error })
    } finally {
      isLoading = false
    }
  }

  const startCountdown = ({ code, expires_in, period }: IssuedCode) => {
    const lifetime = Math.max(expires_in, 1) * SECOND
    const endsAt = Date.now() + lifetime
    const tick = () => {
      const left = endsAt - Date.now()
      const wasClockSetBack = left > lifetime
      if (left <= 0 || wasClockSetBack) {
        onState({ status: 'replacing', code, secondsLeft: 0, period })
        void request()
        return
      }
      onState({ status: 'current', code, secondsLeft: Math.ceil(left / SECOND), period })
      timer = setTimeout(tick, left % SECOND || SECOND)
    }
    tick()
  }

  const start = () => {
    if (isLoading || isStopped) return
    clearTimeout(timer)
    onState({ status: 'loading' })
    void request()
  }

  start()
  return {
    retry: start,
    stop: () => {
      isStopped = true
      clearTimeout(timer)
    },
  }
}

export function inGroups(code: string): string {
  const half = Math.ceil(code.length / 2)
  return `${code.slice(0, half)} ${code.slice(half)}`
}
