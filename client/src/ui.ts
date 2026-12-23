import {
  UI_ANSWER,
  UI_ANSWERED,
  UI_ANSWER_MAX_BYTES,
  UI_CONTEXT,
  UI_FRAME_NAME,
  UI_RESIZE,
  type UiAnswerAnswer,
  type UiAnswerRequest,
  type UiAnsweredMessage,
  type UiContext,
  type UiContextAnswer,
  type UiContextRequest,
  type UiResizeMessage,
} from './protocol'

export type Ui = {
  /** What it's shown with, and what the user answered if they did. */
  context: () => Promise<UiContext>
  /**
   * Tells the chat how big the content is, in px: a block takes its height, one inline its width
   * too. The UI shows once it's told, so call it as soon as the content is there, and when it
   * changes.
   */
  resize: (size: { width?: number; height: number }) => void
  /**
   * Gives the user's answer, which becomes their next message in the chat: small JSON, at most
   * 10 KB, and **never a secret**, as the model reads it and it's stored. Resolves once it's taken.
   * Rejects when it isn't, e.g. as the user answered already on another page: a UI takes one.
   */
  answer: (result: unknown) => Promise<void>
  /**
   * Calls `listener` with the answer when the user gives it while the page is open, here or on
   * another page (`context()` tells of one from before). Returns a function that stops it.
   */
  onAnswered: (listener: (answer: unknown) => void) => () => void
}

/** How long to wait for the chat, in ms. Answering stores and sends a message. */
const CONTEXT_TIMEOUT_MS = 10_000
const ANSWER_TIMEOUT_MS = 30_000

let ui: Ui | null | undefined

/**
 * In a page shown as a UI in the agent's chat (see the tool API's UIs): its parameters, and how to
 * tell its size and give the user's answer. Null in any other page.
 */
export function getUi(): Ui | null {
  if (ui !== undefined) return ui
  if (window.parent === window || !window.name.startsWith(UI_FRAME_NAME)) return (ui = null)
  const listeners = new Set<(answer: unknown) => void>()
  let context: Promise<UiContext> | null = null
  return (ui = {
    context() {
      context ??= askContext((answer) => listeners.forEach((listener) => listener(answer))).catch((err: unknown) => {
        context = null
        throw err
      })
      return context
    },
    resize({ width, height }) {
      if (!Number.isFinite(height) || (width !== undefined && !Number.isFinite(width))) return
      const message: UiResizeMessage = { type: UI_RESIZE, height: Math.max(0, Math.ceil(height)) }
      if (width !== undefined) message.width = Math.max(0, Math.ceil(width))
      window.parent.postMessage(message, window.location.origin)
    },
    answer: giveAnswer,
    onAnswered(listener) {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
  })
}

/** Asks the chat what the UI is shown with; `onAnswered` hears on the same port of its answer. */
function askContext(onAnswered: (answer: unknown) => void): Promise<UiContext> {
  const id = crypto.randomUUID()
  const channel = new MessageChannel()
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      channel.port1.close()
      reject(new Error('the chat did not answer'))
    }, CONTEXT_TIMEOUT_MS)
    channel.port1.onmessage = (event: MessageEvent) => {
      const message = event.data as UiContextAnswer | UiAnsweredMessage | null
      if (message?.type === UI_CONTEXT && message.id === id) {
        clearTimeout(timer)
        resolve(message.context)
      } else if (message?.type === UI_ANSWERED) onAnswered(message.answer)
    }
    window.parent.postMessage({ type: UI_CONTEXT, id } satisfies UiContextRequest, window.location.origin, [
      channel.port2,
    ])
  })
}

function giveAnswer(result: unknown): Promise<void> {
  let json: string | undefined
  try {
    json = JSON.stringify(result)
  } catch {
    json = undefined
  }
  if (json === undefined) return Promise.reject(new TypeError('an answer must be JSON'))
  if (new TextEncoder().encode(json).length > UI_ANSWER_MAX_BYTES) {
    return Promise.reject(new RangeError(`an answer must be at most ${UI_ANSWER_MAX_BYTES} bytes as JSON`))
  }
  const id = crypto.randomUUID()
  const channel = new MessageChannel()
  return new Promise((resolve, reject) => {
    const done = () => {
      clearTimeout(timer)
      channel.port1.close()
    }
    const timer = setTimeout(() => {
      done()
      reject(new Error('the chat did not answer'))
    }, ANSWER_TIMEOUT_MS)
    channel.port1.onmessage = (event: MessageEvent) => {
      const answer = event.data as UiAnswerAnswer | null
      if (answer?.type !== UI_ANSWER || answer.id !== id) return
      done()
      if (answer.error !== undefined) reject(new Error(answer.error))
      else resolve()
    }
    // As JSON has it, so what can't be cloned (a class instance's methods) doesn't matter.
    const request: UiAnswerRequest = { type: UI_ANSWER, id, result: JSON.parse(json) }
    window.parent.postMessage(request, window.location.origin, [channel.port2])
  })
}
