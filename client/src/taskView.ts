import {
  TASK_VIEW_CHANGED,
  TASK_VIEW_CONTEXT,
  TASK_VIEW_FRAME_NAME,
  type TaskViewChangedMessage,
  type TaskViewContext,
  type TaskViewContextAnswer,
  type TaskViewContextRequest,
} from './protocol'

export type TaskView = {
  /** The task as it is now, with the metadata the view needs. */
  context: () => Promise<TaskViewContext>
  /**
   * Calls `listener` with the new context when the task's title, board or needed metadata changes
   * while the page is open. Returns a function that stops it.
   */
  onChange: (listener: (context: TaskViewContext) => void) => () => void
}

/** How long to wait for the kanban, in ms. */
const TIMEOUT_MS = 10_000

let view: TaskView | null | undefined

/**
 * In a page shown as a tab of a task (see kanban/task-view-api): which task that is, and its
 * metadata. Null in any other page.
 */
export function getTaskView(): TaskView | null {
  if (view !== undefined) return view
  if (window.parent === window || !window.name.startsWith(TASK_VIEW_FRAME_NAME)) return (view = null)
  const listeners = new Set<(context: TaskViewContext) => void>()
  let latest: Promise<TaskViewContext> | null = null
  const context = () => {
    latest ??= askContext((changed) => {
      latest = Promise.resolve(changed)
      listeners.forEach((listener) => listener(changed))
    }).catch((err: unknown) => {
      latest = null
      throw err
    })
    return latest
  }
  return (view = {
    context,
    onChange(listener) {
      listeners.add(listener)
      // Changes come to those who asked for the context.
      context().catch(() => {})
      return () => listeners.delete(listener)
    },
  })
}

/** Asks the kanban for the context; `onChanged` hears on the same port of later ones. */
function askContext(onChanged: (context: TaskViewContext) => void): Promise<TaskViewContext> {
  const id = crypto.randomUUID()
  const channel = new MessageChannel()
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      channel.port1.close()
      reject(new Error('the kanban did not answer'))
    }, TIMEOUT_MS)
    channel.port1.onmessage = (event: MessageEvent) => {
      const message = event.data as TaskViewContextAnswer | TaskViewChangedMessage | null
      if (message?.type === TASK_VIEW_CONTEXT && message.id === id) {
        clearTimeout(timer)
        resolve(message.context)
      } else if (message?.type === TASK_VIEW_CHANGED) onChanged(message.context)
    }
    const request: TaskViewContextRequest = { type: TASK_VIEW_CONTEXT, id }
    window.parent.postMessage(request, window.location.origin, [channel.port2])
  })
}
