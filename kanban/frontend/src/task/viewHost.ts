import {
  MODAL_OPEN,
  TASK_VIEW_CHANGED,
  TASK_VIEW_CONTEXT,
  type ModalOpenRequest,
  type TaskViewChangedMessage,
  type TaskViewContext,
  type TaskViewContextAnswer,
} from '@brxsys/client'

/**
 * Answers the messages of one view's page, which the caller has checked to come from it (see
 * kanban/task-view-api). `openModal` passes a request on to the shell, which answers on the port.
 */
export function createViewHost(first: TaskViewContext, openModal: (request: ModalOpenRequest, port: MessagePort) => void) {
  let context = first
  /** Where the page hears of changes, once it asked. */
  let asked: MessagePort | null = null
  return {
    take(data: unknown, port: MessagePort | undefined) {
      if (typeof data !== 'object' || data === null || !port) return
      const { type, id } = data as { type?: unknown; id?: unknown }
      // Only this one of the modal messages: the others are a modal's page's, about its own modal.
      if (type === MODAL_OPEN) return openModal(data as ModalOpenRequest, port)
      if (type !== TASK_VIEW_CONTEXT || typeof id !== 'string') return
      asked?.close()
      asked = port
      port.postMessage({ type: TASK_VIEW_CONTEXT, id, context } satisfies TaskViewContextAnswer)
    },
    /** Tells the page of the context, if it's another than the last. */
    show(next: TaskViewContext) {
      if (JSON.stringify(next) === JSON.stringify(context)) return
      context = next
      asked?.postMessage({ type: TASK_VIEW_CHANGED, context } satisfies TaskViewChangedMessage)
    },
    close: () => asked?.close(),
  }
}
