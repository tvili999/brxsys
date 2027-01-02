import type { Api } from './api'

/** What the page shows of a UI. */
export type State =
  | { kind: 'loading' }
  /** `written` is how many bytes there are of it; `fixing` that it broke and is written again. */
  | { kind: 'making'; written: number; fixing: boolean }
  | { kind: 'ready'; design: number; html: string; styles: string }
  | { kind: 'failed'; message: string; canRetry: boolean }

/** A UI from being made to being there: the viewmodel of `ShowUi`. */
export type Making = {
  getState: () => State
  subscribe: (listener: () => void) => () => void
  /** Follows the UI until it's there or failed. Returns a function that stops it. */
  follow: () => () => void
  /** The UI shown failed when it ran. */
  broken: (design: number, error: string) => void
  /** The user wants to try a failed one again. */
  retry: () => void
}

const POLL_MS = 500
/** How many times in a row asking may fail, e.g. while the package restarts, and how long between. */
const MAX_FAILURES = 6
const FAILURE_WAIT_MS = 1_500

const GONE: State = { kind: 'failed', message: 'This UI isn’t there any more.', canRetry: false }

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms))

export function createMaking(api: Api, reference: string | undefined): Making {
  const listeners = new Set<() => void>()
  let state: State = { kind: 'loading' }
  /** The one that follows now: an older one stops when it sees another. */
  let following: object | null = null
  /** Whether the UI itself failed, not only asking for it: then it has to be made again. */
  let uiFailed = false

  const set = (next: State) => {
    state = next
    listeners.forEach((listener) => listener())
  }

  /** Asks until the UI is there or failed, after telling the backend something (`first`). */
  const run = async (first?: () => Promise<void>) => {
    const me = (following = {})
    if (reference === undefined) return set(GONE)
    uiFailed = false
    let told = first === undefined
    let failures = 0
    while (following === me) {
      let wait = POLL_MS
      try {
        if (!told) await first?.()
        told = true
        const view = await api.view(reference)
        const styles = view?.state === 'ready' ? await api.styles() : ''
        if (following !== me) return
        failures = 0
        if (!view) return set(GONE)
        if (view.state === 'ready') return set({ kind: 'ready', design: view.design, html: view.html, styles })
        if (view.state === 'failed') {
          uiFailed = true
          return set({ kind: 'failed', message: `The UI couldn’t be made: ${view.error}`, canRetry: true })
        }
        set({ kind: 'making', written: view.written, fixing: view.fixing })
      } catch (err) {
        if (following !== me) return
        if (++failures >= MAX_FAILURES) {
          const reason = err instanceof Error ? err.message : String(err)
          return set({ kind: 'failed', message: `The UI couldn’t be loaded: ${reason}`, canRetry: true })
        }
        wait = FAILURE_WAIT_MS
      }
      await sleep(wait)
    }
  }

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    follow() {
      void run()
      return () => {
        following = null
      }
    },
    broken(design, error) {
      if (state.kind !== 'ready' || state.design !== design || reference === undefined) return
      set({ kind: 'making', written: 0, fixing: true })
      void run(() => api.broken(reference, design, error))
    },
    retry() {
      if (state.kind !== 'failed' || !state.canRetry || reference === undefined) return
      set({ kind: 'loading' })
      void run(uiFailed ? () => api.retry(reference) : undefined)
    },
  }
}
