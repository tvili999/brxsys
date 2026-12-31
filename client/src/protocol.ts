// The token handshake between a package page and the frame that embeds it. Both sides are on the
// system's origin. The page only asks; the embedding frame decides which package the page is and
// answers with a token for it, so a page can't ask for another package's token.

/**
 * Posted by a page to `window.parent`, with a `MessagePort` transferred along (`event.ports[0]`)
 * for the answer.
 */
export const TOKEN_REQUEST = 'brxsys:token-request'
/**
 * The parent's answer, posted on the request's port. Pages from before the port came without one:
 * those get it posted back to the requesting frame's window.
 */
export const TOKEN_RESPONSE = 'brxsys:token'

export type TokenRequest = { type: typeof TOKEN_REQUEST; id: string }

/** A token for a user inside a package, as the system's `POST /api/auth/package-token` returns it. */
export type Grant = {
  token: string
  /** Seconds until it expires. */
  expires_in: number
  package: string
  user: { id: number; username: string }
}

export type TokenResponse = { type: typeof TOKEN_RESPONSE; id: string } & (
  | { grant: Grant; error?: undefined }
  | { grant?: undefined; error: string }
)

export function isTokenRequest(data: unknown): data is TokenRequest {
  return (
    typeof data === 'object' &&
    data !== null &&
    (data as TokenRequest).type === TOKEN_REQUEST &&
    typeof (data as TokenRequest).id === 'string'
  )
}

export function isTokenResponse(data: unknown): data is TokenResponse {
  return (
    typeof data === 'object' &&
    data !== null &&
    (data as TokenResponse).type === TOKEN_RESPONSE &&
    typeof (data as TokenResponse).id === 'string'
  )
}

/** Where the system serves a package's path, e.g. `/pkg/demo_app/`. */
export function packageUrl(pkg: string, path = '/'): string {
  return `/pkg/${pkg}${path.startsWith('/') ? path : `/${path}`}`
}

// Modals: a package page asks the shell to open another package's page in a modal on top of
// everything. Same style as the token handshake: every message is on the system's origin and
// posted to `window.parent`; a request carries a `MessagePort` for its answers.

/**
 * Opener → shell: open `url` (a package URL on this origin, `/pkg/<package>/<path>`) in a modal.
 * Posted with a `MessagePort`, on which the shell answers `MODAL_OPENED` or `MODAL_ERROR`, and later
 * `MODAL_CLOSED`.
 */
export const MODAL_OPEN = 'brxsys:modal-open'
/** Shell → opener, on the open request's port: the modal is open. */
export const MODAL_OPENED = 'brxsys:modal-opened'
/** Shell → opener, on the open request's port: the request was refused. */
export const MODAL_ERROR = 'brxsys:modal-error'
/** Shell → opener, on the open request's port: the modal closed, with the page's result if any. */
export const MODAL_CLOSED = 'brxsys:modal-closed'
/**
 * Modal page → shell, with a `MessagePort`: asks what the modal was opened with. Answered on the
 * port with the same type and `opener` and `data`, or with `error`.
 */
export const MODAL_CONTEXT = 'brxsys:modal-context'
/** Modal page → shell: close this modal, with an optional JSON `result` for the opener. */
export const MODAL_CLOSE = 'brxsys:modal-close'
/** Modal page → shell: the page's content is `height` px tall (`small` and `medium` modals grow to it). */
export const MODAL_RESIZE = 'brxsys:modal-resize'
/** Modal page → shell: the dialog's accessible name. */
export const MODAL_TITLE = 'brxsys:modal-title'

/** `full` is the whole viewport. Below 640 px wide every size is full-screen. */
export const MODAL_SIZES = ['small', 'medium', 'large', 'full'] as const
export type ModalSize = (typeof MODAL_SIZES)[number]

/** The most a modal's `data` (and its page's `result`) may be, serialized as JSON, in bytes. */
export const MODAL_DATA_MAX_BYTES = 1024 * 1024

/** The `name` of a modal's iframe starts with this: how a page knows it's shown in a modal. */
export const MODAL_FRAME_NAME = 'brxsys-modal'

/**
 * Set to `true` on a modal page's `window` by `getModal()`, which then closes the modal on Escape
 * itself. In a modal page without it (one not using the client, or a server's error page) the
 * shell, which reaches same-origin frames, handles Escape instead.
 */
export const MODAL_ESCAPE_HANDLED = '__brxsysModalEscape'

// UIs in the agent's chat: a package's page shown in a reply (see the tool API's UIs). Same style as
// modals; the embedding frame is the agent's page.

/** The `name` of a UI's iframe starts with this: how a page knows it's shown as one. */
export const UI_FRAME_NAME = 'brxsys-ui'
/**
 * UI page → chat, with a `MessagePort`: asks what it's shown with. Answered on the port with the same
 * type and `context`. The port stays open, for `UI_ANSWERED`.
 */
export const UI_CONTEXT = 'brxsys:ui-context'
/** UI page → chat: the page's content is this big, in px. */
export const UI_RESIZE = 'brxsys:ui-resize'
/**
 * UI page → chat, with a `MessagePort`: the user's answer, small JSON. Answered on the port with the
 * same type once it's taken, with `error` when it's refused.
 */
export const UI_ANSWER = 'brxsys:ui-answer'
/** Chat → UI page, on the context request's port: it was answered, here or on another page. */
export const UI_ANSWERED = 'brxsys:ui-answered'

/** The most a UI's answer may be, serialized as JSON, in bytes. */
export const UI_ANSWER_MAX_BYTES = 10_000

/** `inline` is in the middle of a sentence, `block` on its own. */
export type UiDisplay = 'inline' | 'block'

export type UiContext = {
  /** The UI's id in the chat: the one of its reference, `brx-ui:<id>`. */
  id: number
  /** Its name, as the package lists it. */
  name: string
  display: UiDisplay
  /** As its `params` schema describes them. */
  params: unknown
  /** What the package gave back when it was told of this UI (`prepare` in the tool API), if it did. */
  reference?: string
  /** Whether the user answered it already, e.g. before a reload, and with what. */
  answered: boolean
  answer?: unknown
}

export type UiContextRequest = { type: typeof UI_CONTEXT; id: string }
export type UiContextAnswer = { type: typeof UI_CONTEXT; id: string; context: UiContext }
export type UiAnsweredMessage = { type: typeof UI_ANSWERED; answer: unknown }
export type UiResizeMessage = { type: typeof UI_RESIZE; width?: number; height: number }
export type UiAnswerRequest = { type: typeof UI_ANSWER; id: string; result: unknown }
export type UiAnswerAnswer = { type: typeof UI_ANSWER; id: string; error?: string }

// Views of a task: a package's page shown as a tab of a task (see kanban/task-view-api). The
// embedding frame is the kanban's page.

/** The `name` of a view's iframe starts with this: how a page knows it's shown in a task. */
export const TASK_VIEW_FRAME_NAME = 'brxsys-task-view'
/**
 * View page → kanban, with a `MessagePort`: asks which task it's shown in. Answered on the port with
 * the same type and `context`. The port stays open, for `TASK_VIEW_CHANGED`.
 */
export const TASK_VIEW_CONTEXT = 'brxsys:task-view-context'
/** Kanban → view page, on the context request's port: the task changed; the whole `context` again. */
export const TASK_VIEW_CHANGED = 'brxsys:task-view-changed'

export type TaskViewContext = {
  task: { id: number; board_id: number; title: string }
  /** The task's values of the names the view `needs`, and no others. */
  metadata: Record<string, string>
}

export type TaskViewContextRequest = { type: typeof TASK_VIEW_CONTEXT; id: string }
export type TaskViewContextAnswer = { type: typeof TASK_VIEW_CONTEXT; id: string; context: TaskViewContext }
export type TaskViewChangedMessage = { type: typeof TASK_VIEW_CHANGED; context: TaskViewContext }

export type ModalOpenRequest = {
  type: typeof MODAL_OPEN
  id: string
  url: string
  size?: ModalSize
  data?: unknown
}

export type ModalOpenAnswer =
  | { type: typeof MODAL_OPENED; id: string }
  | { type: typeof MODAL_ERROR; id: string; error: string }
  | { type: typeof MODAL_CLOSED; id: string; result?: unknown }

export type ModalContextRequest = { type: typeof MODAL_CONTEXT; id: string }

export type ModalContextAnswer = { type: typeof MODAL_CONTEXT; id: string } & (
  | { opener: string; data: unknown; error?: undefined }
  | { error: string }
)

export type ModalCloseMessage = { type: typeof MODAL_CLOSE; result?: unknown }
export type ModalResizeMessage = { type: typeof MODAL_RESIZE; height: number }
export type ModalTitleMessage = { type: typeof MODAL_TITLE; title: string }

/** Whether `data` is one of the modal messages (any `brxsys:modal-…` type), to be checked further. */
export function isModalMessage(data: unknown): data is { type: string; id?: unknown } {
  return (
    typeof data === 'object' &&
    data !== null &&
    typeof (data as { type?: unknown }).type === 'string' &&
    (data as { type: string }).type.startsWith('brxsys:modal-')
  )
}
