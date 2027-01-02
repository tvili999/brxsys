import type { Api } from './api'

/** What the page shows of a UI. */
export type State =
  | { kind: 'loading' }
  /** `written` is how many bytes there are of it; `fixing` that it broke and is written again. */
  | { kind: 'making'; written: number; fixing: boolean }
  | Ready
  /** `design` is the code that failed, if there's any. */
  | { kind: 'failed'; message: string; canRetry: boolean; design?: number }

type Ready = {
  kind: 'ready'
  design: number
  html: string
  styles: string
  canGoBack: boolean
  /** What goes on while the UI stays as it is, with how many bytes there are of a fix. */
  busy: { doing: 'fixing' | 'going back'; written: number } | null
  /** Why it's still the same UI after the user asked for a fix or to go back. */
  message: string | null
}

/** A UI from being made to being there: the viewmodel of `ShowUi`. */
export type Making = {
  getState: () => State
  subscribe: (listener: () => void) => () => void
  /** Follows the UI until it's there or failed. Returns a function that stops it. */
  follow: () => () => void
  /** The UI shown failed when it ran. */
  broken: (design: number, error: string) => void
  /** The UI shown had an error while it was used, which a fix is told of. */
  heardError: (design: number, error: string) => void
  /** The user wants to try a failed one again. */
  retry: () => void
  /** The user says that something is wrong with the UI, maybe what. */
  fix: (wrong: string) => void
  /** The user wants the UI back as it was before the last fix. */
  goBack: () => void
  /** The user answered the UI shown here: it stays as it is, whatever goes on with it. */
  answered: (design: number) => void
  /** They answered it on another page, which may have shown another design. */
  answeredElsewhere: () => void
}

const POLL_MS = 500
/** How many times in a row asking may fail, e.g. while the package restarts, and how long between. */
const MAX_FAILURES = 6
const FAILURE_WAIT_MS = 1_500

/** How many errors of a UI are kept, the newest. */
const MAX_ERRORS = 10

const GONE: State = { kind: 'failed', message: 'This UI isn’t there any more.', canRetry: false }

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms))

/** The design that the user can have fixed now, if there's one. */
export function fixable(state: State): number | undefined {
  if (state.kind === 'failed') return state.design
  return state.kind === 'ready' && !state.busy ? state.design : undefined
}

/** `isAnswered` says that the user answered the UI before this page was opened. */
export function createMaking(api: Api, reference: string | undefined, isAnswered = false): Making {
  const listeners = new Set<() => void>()
  let state: State = { kind: 'loading' }
  /** The one that follows now: an older one stops when it sees another. */
  let following: object | null = null
  /** Whether the UI itself failed, not only asking for it: then it has to be made again. */
  let uiFailed = false
  /** The errors the design shown had while it was used. */
  let errors: { design: number; texts: string[] } | null = null

  const set = (next: State) => {
    state = next
    listeners.forEach((listener) => listener())
  }

  /** Has the backend keep the design that was answered. When it can't, the next page opened does. */
  const keep = (design: number) => {
    if (reference !== undefined) api.answered(reference, design).catch(() => {})
  }

  /** Asks until the UI is there or failed, after telling the backend something (`first`). */
  const run = async (first?: () => Promise<void>) => {
    const me = (following = {})
    if (reference === undefined) return set(GONE)
    uiFailed = false
    /** Whether it was being made or changed since: an older failure is no news. */
    let changing = first !== undefined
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
        if (view.state === 'ready') {
          const { design, html, can_go_back: canGoBack, fixing, error } = view
          const busy = fixing === undefined ? null : { doing: 'fixing' as const, written: fixing }
          if (isAnswered && !view.answered) keep(design)
          const message = changing && !busy && error !== undefined ? `The UI couldn’t be fixed: ${error}` : null
          set({ kind: 'ready', design, html, styles, canGoBack, busy, message })
          if (!busy) return
          changing = true
          await sleep(POLL_MS)
          continue
        }
        if (view.state === 'failed') {
          uiFailed = true
          const message = `The UI couldn’t be made: ${view.error}`
          return set({ kind: 'failed', message, canRetry: true, design: view.design })
        }
        changing = true
        set({ kind: 'making', written: view.written, fixing: view.fixing })
      } catch (err) {
        if (following !== me) return
        if (++failures >= MAX_FAILURES) {
          const reason = err instanceof Error ? err.message : String(err)
          // The one that's there stays.
          if (state.kind === 'ready') {
            const what = state.busy?.doing === 'going back' ? 'go back' : 'be fixed'
            return set({ ...state, busy: null, message: `The UI couldn’t ${what}: ${reason}` })
          }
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
    heardError(design, error) {
      if (errors?.design !== design) errors = { design, texts: [] }
      if (!errors.texts.includes(error)) errors.texts = [...errors.texts, error].slice(-MAX_ERRORS)
    },
    fix(wrong) {
      const design = fixable(state)
      if (design === undefined || reference === undefined) return
      if (state.kind === 'ready') set({ ...state, busy: { doing: 'fixing', written: 0 }, message: null })
      else set({ kind: 'making', written: 0, fixing: true })
      const texts = errors?.design === design ? errors.texts : []
      void run(() => api.fix(reference, { design, wrong, errors: texts }))
    },
    goBack() {
      if (state.kind !== 'ready' || !state.canGoBack || state.busy || reference === undefined) return
      const { design } = state
      set({ ...state, busy: { doing: 'going back', written: 0 }, message: null })
      void run(() => api.back(reference, design))
    },
    answered(design) {
      following = null
      if (state.kind === 'ready') set({ ...state, busy: null, message: null })
      keep(design)
    },
    answeredElsewhere() {
      void run()
    },
    retry() {
      if (state.kind !== 'failed' || !state.canRetry || reference === undefined) return
      set({ kind: 'loading' })
      void run(uiFailed ? () => api.retry(reference) : undefined)
    },
  }
}
