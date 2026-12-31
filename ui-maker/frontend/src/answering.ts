import { misfit, type Schema } from './frame/misfit.js'

export type AnswerState =
  | { kind: 'open' }
  /** The chat takes it. */
  | { kind: 'sending' }
  /** Here or on another page, now or before. */
  | { kind: 'answered'; answer: unknown }

/** The user's answer of a UI: a viewmodel of `ShowUi`. */
export type Answering = {
  getState: () => AnswerState
  subscribe: (listener: () => void) => () => void
  /** The user answered already, or on another page. */
  heard: (answer: unknown) => void
  /**
   * The UI gives an answer. It comes from code that isn't trusted, so it's only taken when it fits and the
   * user did something in the UI (`byUser`). Resolves to why it's refused, for the user, or to null.
   */
  submit: (value: unknown, byUser: boolean) => Promise<string | null>
}

/** `send` gives the answer to the chat, which takes one; `output` is what it has to fit. */
export function createAnswering(output: Schema, send: (answer: unknown) => Promise<void>): Answering {
  const listeners = new Set<() => void>()
  let state: AnswerState = { kind: 'open' }
  const set = (next: AnswerState) => {
    // What was answered first is what the chat has.
    if (state.kind === 'answered') return
    state = next
    listeners.forEach((listener) => listener())
  }

  return {
    getState: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    heard: (answer) => set({ kind: 'answered', answer }),
    async submit(value, byUser) {
      if (state.kind !== 'open') return 'It’s answered already'
      if (!byUser) return 'Only you can answer: click the button'
      const wrong = misfit(output, value)
      if (wrong !== null) return wrong
      set({ kind: 'sending' })
      try {
        await send(value)
      } catch (err) {
        set({ kind: 'open' })
        return `The answer couldn’t be sent: ${err instanceof Error ? err.message : String(err)}`
      }
      set({ kind: 'answered', answer: value })
      return null
    },
  }
}
