import { ApiError } from '../api'
import type { Session } from '../auth/AuthContext'
import { failureOf, type ProviderFailure } from './providerFailure'

const TRIES_DURING_A_RESTART = 15
const RETRY_MS = 2000

export type Finished = ({ outcome: 'logged_in' } & Session) | { outcome: 'connected' }

export type FinishResult = Finished | { outcome: 'failed'; failure: ProviderFailure }

export async function finishAtSystem(
  finish: () => Promise<Finished>,
  wait: (ms: number) => Promise<void> = sleep,
): Promise<FinishResult> {
  for (let tries = 1; ; tries += 1) {
    try {
      return await finish()
    } catch (err) {
      if (!isRestarting(err) || tries === TRIES_DURING_A_RESTART) {
        return { outcome: 'failed', failure: failureOf(err) }
      }
      await wait(RETRY_MS)
    }
  }
}

function isRestarting(err: unknown): boolean {
  if (!(err instanceof ApiError)) return true
  return err.status >= 500 && err.failure === null
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms))
}
