import {
  MODAL_CLOSE,
  MODAL_CLOSED,
  MODAL_CONTEXT,
  MODAL_DATA_MAX_BYTES,
  MODAL_ERROR,
  MODAL_ESCAPE_HANDLED,
  MODAL_FRAME_NAME,
  MODAL_OPEN,
  MODAL_OPENED,
  MODAL_RESIZE,
  MODAL_TITLE,
  type ModalCloseMessage,
  type ModalContextAnswer,
  type ModalContextRequest,
  type ModalOpenAnswer,
  type ModalOpenRequest,
  type ModalResizeMessage,
  type ModalSize,
  type ModalTitleMessage,
} from './protocol'

export type OpenModalOptions = {
  /** `medium` by default. Below 640 px wide every size is full-screen. */
  size?: ModalSize
  /** JSON handed to the modal page (`getModal().context()`), at most 1 MB serialized. */
  data?: unknown
}

export type ModalContext = {
  /**
   * The package whose page opened the modal, as the shell knows it. For a UI in the agent's chat
   * that's the agent, which passes its request on, not the UI's package.
   */
  opener: string
  data: unknown
}

export type Modal = {
  /** What the modal was opened with. */
  context: () => Promise<ModalContext>
  /**
   * Closes the modal; the opener's `openModal` resolves with `result`. Throws when `result` isn't
   * JSON or is over 1 MB as JSON (the shell would refuse it), and the modal stays open.
   */
  close: (result?: unknown) => void
  /** Tells the shell how tall the content is: `small` and `medium` modals grow to it. */
  resize: (height: number) => void
  /** The dialog's accessible name. */
  setTitle: (title: string) => void
}

/** How long to wait for the shell to say whether it opened the modal, or for the context, in ms. */
const ANSWER_TIMEOUT_MS = 10_000

/**
 * Asks the shell to open `url` (a page of any package on this origin; relative URLs are resolved
 * against this page's) in a modal. Resolves when the modal closes, with the modal page's result
 * (`undefined` when the user dismissed it). Rejects when the shell refuses, or when there's no shell
 * to ask (the page isn't embedded): then open the URL some other way, e.g. in a new tab. A UI in the
 * agent's chat can use it too.
 */
export function openModal(url: string, { size, data }: OpenModalOptions = {}): Promise<{ result?: unknown }> {
  if (window.parent === window) return Promise.reject(new Error('the page is not shown in the shell'))
  let href: string
  try {
    href = new URL(url, window.location.href).href
  } catch {
    return Promise.reject(new Error(`not a URL: ${url}`))
  }
  const id = crypto.randomUUID()
  const channel = new MessageChannel()
  return new Promise((resolve, reject) => {
    let opened = false
    const done = () => {
      clearTimeout(timer)
      channel.port1.close()
    }
    const timer = setTimeout(() => {
      done()
      reject(new Error('the shell did not answer'))
    }, ANSWER_TIMEOUT_MS)
    channel.port1.onmessage = (event: MessageEvent) => {
      const answer = event.data as ModalOpenAnswer | null
      if (typeof answer !== 'object' || answer === null || answer.id !== id) return
      if (answer.type === MODAL_OPENED && !opened) {
        opened = true
        clearTimeout(timer)
      } else if (answer.type === MODAL_ERROR && !opened) {
        done()
        reject(new Error(answer.error))
      } else if (answer.type === MODAL_CLOSED) {
        done()
        resolve(answer.result !== undefined ? { result: answer.result } : {})
      }
    }
    const request: ModalOpenRequest = { type: MODAL_OPEN, id, url: href }
    if (size !== undefined) request.size = size
    if (data !== undefined) request.data = data
    try {
      window.parent.postMessage(request, window.location.origin, [channel.port2])
    } catch (err) {
      // `data` that can't be cloned (a function, a DOM node).
      done()
      reject(err instanceof Error ? err : new Error(String(err)))
    }
  })
}

let modal: Modal | null | undefined

/**
 * In a page shown in a shell modal: what it was opened with, and how to close, resize and name it.
 * Null in any other page. It also closes the modal on `Escape` in this page (which never reaches
 * the shell's document), unless a handler called `preventDefault()` on the keydown, or a dialog or
 * popover of the page's own is open (Escape is for that).
 */
export function getModal(): Modal | null {
  if (modal !== undefined) return modal
  if (window.parent === window || !window.name.startsWith(MODAL_FRAME_NAME)) return (modal = null)
  const post = (message: ModalCloseMessage | ModalResizeMessage | ModalTitleMessage) =>
    window.parent.postMessage(message, window.location.origin)
  let context: Promise<ModalContext> | null = null
  const close = (result?: unknown) => {
    const message: ModalCloseMessage = { type: MODAL_CLOSE }
    if (result !== undefined) {
      checkResult(result)
      message.result = result
    }
    post(message)
  }
  // Escape is this page's to handle now, not the shell's.
  Object.assign(window, { [MODAL_ESCAPE_HANDLED]: true })
  window.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || event.isComposing) return
    // Escape closes the page's own dialog or popover first: the browser does that after the event.
    if (document.querySelector('dialog[open], :popover-open')) return
    // After every other listener has had its say, also those added later on the window.
    setTimeout(() => {
      if (!event.defaultPrevented) close()
    })
  })
  return (modal = {
    context() {
      context ??= askContext().catch((err: unknown) => {
        context = null
        throw err
      })
      return context
    },
    close,
    resize(height) {
      if (Number.isFinite(height)) post({ type: MODAL_RESIZE, height: Math.max(0, Math.ceil(height)) })
    },
    setTitle(title) {
      post({ type: MODAL_TITLE, title: String(title) })
    },
  })
}

/** Throws unless `result` is JSON of at most `MODAL_DATA_MAX_BYTES`, as the shell wants it. */
function checkResult(result: unknown) {
  let json: string | undefined
  try {
    json = JSON.stringify(result)
  } catch {
    json = undefined
  }
  if (json === undefined) throw new TypeError('the modal result must be JSON')
  if (new TextEncoder().encode(json).length > MODAL_DATA_MAX_BYTES) {
    throw new RangeError(`the modal result is over ${MODAL_DATA_MAX_BYTES / 1024 / 1024} MB as JSON`)
  }
}

/** Asks the shell for the modal's context, on a port of its own like the token request. */
function askContext(): Promise<ModalContext> {
  const id = crypto.randomUUID()
  const channel = new MessageChannel()
  return new Promise((resolve, reject) => {
    const done = () => {
      clearTimeout(timer)
      channel.port1.close()
    }
    const timer = setTimeout(() => {
      done()
      reject(new Error('the shell did not answer'))
    }, ANSWER_TIMEOUT_MS)
    channel.port1.onmessage = (event: MessageEvent) => {
      const answer = event.data as ModalContextAnswer | null
      if (typeof answer !== 'object' || answer === null || answer.type !== MODAL_CONTEXT || answer.id !== id) {
        return
      }
      done()
      if (answer.error !== undefined) reject(new Error(answer.error))
      else resolve({ opener: answer.opener, data: answer.data })
    }
    window.parent.postMessage({ type: MODAL_CONTEXT, id } satisfies ModalContextRequest, window.location.origin, [
      channel.port2,
    ])
  })
}
