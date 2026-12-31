import {
  MODAL_ERROR,
  MODAL_OPEN,
  UI_ANSWER,
  UI_ANSWERED,
  UI_CONTEXT,
  UI_FRAME_NAME,
  UI_RESIZE,
  packageUrl,
  showsPackage,
  type ModalOpenAnswer,
  type ModalOpenRequest,
  type UiAnswerAnswer,
  type UiAnswerRequest,
  type UiAnsweredMessage,
  type UiContextAnswer,
  type UiContextRequest,
  type UiDisplay,
  type UiResizeMessage,
} from '@brxsys/client'
import { cx } from '@brxsys/ui-kit'
import { useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import type { PackageUi } from '../api'
import { frameHost } from '../session'
import { UisContext } from './uis'

/** How far from the view a UI's page starts to load, so it's there when it's scrolled to. */
const NEAR = '400px'
/** A page that hasn't asked for its parameters by then is taken for broken, in ms. It still shows if
 * it asks later (a dev server's first load). */
const LOAD_TIMEOUT_MS = 20_000
/** A page that knows its parameters but doesn't tell its size shows after this, in ms. */
const UNSIZED_MS = 1_500
/** How big a UI may be, in px: a taller block scrolls inside, and an inline one mustn't tear the
 * lines around it apart. */
const MAX_HEIGHT: Record<UiDisplay, number> = { inline: 48, block: 1200 }
/** The size of a page that doesn't tell its own, in px. */
const DEFAULT_SIZE: Record<UiDisplay, Size> = { inline: { width: 120, height: 24 }, block: { height: 160 } }
const MAX_REASON_CHARS = 120

type Size = { width?: number; height: number }

/** How big each UI was last, so that one shown again (another session and back) keeps its place in
 * the list while it loads. */
const sizes = new Map<string, Size>()

let frames = 0

/**
 * A package's UI in a reply: its page in an iframe, as the user in that package. It loads once it
 * comes near the view, and the link's text (`label`) shows until the page is there, or with a
 * reason when it doesn't load. The page's side is `getUi()` of `@brxsys/client`.
 */
export function PackageUiFrame({ ui, display, label }: { ui: PackageUi; display: UiDisplay; label: ReactNode }) {
  const info = useContext(UisContext)
  const box = useRef<HTMLSpanElement>(null)
  const iframe = useRef<HTMLIFrameElement>(null)
  /** Where the page hears that it was answered. */
  const port = useRef<MessagePort | null>(null)
  const [name] = useState(() => `${UI_FRAME_NAME}-${++frames}`)
  const [near, setNear] = useState(() => typeof IntersectionObserver === 'undefined')
  const [shown, setShown] = useState(false)
  const [failed, setFailed] = useState<string | null>(null)
  const sizeKey = `${ui.id}:${display}`
  const [size, setSize] = useState<Size | null>(() => sizes.get(sizeKey) ?? null)

  useEffect(() => {
    const element = box.current
    if (!element || near) return
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) setNear(true)
      },
      // The list scrolls, not the page: margins only count for the root they're given with.
      { root: element.closest('.chat-messages'), rootMargin: `${NEAR} 0px` },
    )
    observer.observe(element)
    return () => observer.disconnect()
  }, [near])

  const latest = useRef({ ui, info })
  useEffect(() => {
    latest.current = { ui, info }
  })

  const pkg = ui.package
  useEffect(() => {
    const frame = iframe.current
    if (!near || !frame) return
    const unregister = frameHost.register(frame, pkg)
    let unsized: number | undefined
    const timeout = window.setTimeout(() => setFailed('its page didn’t load'), LOAD_TIMEOUT_MS)

    const onContext = ({ id }: UiContextRequest, to: MessagePort) => {
      window.clearTimeout(timeout)
      const { ui } = latest.current
      port.current?.close()
      port.current = to
      // A page opened after the theme changed would take the new one, unlike the chat around it.
      frame.contentDocument!.documentElement.dataset.theme = document.documentElement.dataset.theme
      const answered = ui.answered_at !== null
      const answer: UiContextAnswer = {
        type: UI_CONTEXT,
        id,
        context: { id: ui.id, name: ui.name, display, params: ui.params, answered },
      }
      if (ui.reference !== null) answer.context.reference = ui.reference
      if (answered) answer.context.answer = ui.answer
      to.postMessage(answer)
      window.clearTimeout(unsized)
      unsized = window.setTimeout(() => {
        setFailed(null)
        setShown(true)
      }, UNSIZED_MS)
    }
    const onResize = ({ width, height }: UiResizeMessage) => {
      if (!Number.isFinite(height) || (width !== undefined && !Number.isFinite(width))) return
      const next: Size = { height: Math.min(Math.max(height, 1), MAX_HEIGHT[display]) }
      if (display === 'inline' && width !== undefined) next.width = Math.max(width, 1)
      sizes.set(sizeKey, next)
      setSize((size) => (size?.height === next.height && size.width === next.width ? size : next))
      window.clearTimeout(timeout)
      window.clearTimeout(unsized)
      setFailed(null)
      setShown(true)
    }
    const onAnswer = ({ id, result }: UiAnswerRequest, to: MessagePort) => {
      const reply = (error?: string) => to.postMessage({ type: UI_ANSWER, id, error } satisfies UiAnswerAnswer)
      const { ui, info } = latest.current
      if (!info) return reply('the chat can’t take an answer here')
      info.onAnswer(ui.id, result).then(
        () => reply(),
        (err: unknown) => reply(err instanceof Error ? err.message : String(err)),
      )
    }
    // The shell answers only the frames it shows itself, so a UI's `openModal` goes through here. The
    // port goes along: the shell's answers go straight to the page. It checks the request.
    const onModalOpen = (request: ModalOpenRequest, to: MessagePort) => {
      if (window.parent !== window) return window.parent.postMessage(request, window.location.origin, [to])
      const error = 'the chat is not shown in the shell'
      to.postMessage({ type: MODAL_ERROR, id: request.id, error } satisfies ModalOpenAnswer)
      to.close()
    }
    const onMessage = (event: MessageEvent) => {
      if (event.source !== frame.contentWindow || event.origin !== window.location.origin) return
      // A frame that went to another package's page gets nothing of this one's.
      if (!frame.contentWindow || !showsPackage(frame.contentWindow, pkg)) return
      const message = event.data as UiContextRequest | UiResizeMessage | UiAnswerRequest | ModalOpenRequest | null
      const [to] = event.ports
      if (message?.type === UI_CONTEXT && to) onContext(message, to)
      else if (message?.type === UI_RESIZE) onResize(message)
      else if (message?.type === UI_ANSWER && to) onAnswer(message, to)
      // Only this one of the modal messages: the others are a modal's page's, about its own modal.
      else if (message?.type === MODAL_OPEN && to) onModalOpen(message, to)
    }
    // The system or the package answered an error instead of the page.
    const onLoad = () => {
      const error = pageError(frame)
      if (error === null) return
      window.clearTimeout(timeout)
      setFailed(error)
    }
    window.addEventListener('message', onMessage)
    frame.addEventListener('load', onLoad)
    return () => {
      unregister()
      window.clearTimeout(timeout)
      window.clearTimeout(unsized)
      window.removeEventListener('message', onMessage)
      frame.removeEventListener('load', onLoad)
      port.current?.close()
      port.current = null
    }
  }, [near, pkg, display, sizeKey])

  // The page keeps the chat's theme, also when that changes while it's open.
  useEffect(() => {
    const chat = document.documentElement
    const observer = new MutationObserver(() => {
      const frame = iframe.current
      if (!frame?.contentWindow || !showsPackage(frame.contentWindow, pkg)) return
      frame.contentDocument!.documentElement.dataset.theme = chat.dataset.theme
    })
    observer.observe(chat, { attributeFilter: ['data-theme'] })
    return () => observer.disconnect()
  }, [pkg])

  // Answered while the page is open, here or elsewhere: it hears of it.
  const answeredAtFirst = useRef(ui.answered_at !== null)
  useEffect(() => {
    if (ui.answered_at === null || answeredAtFirst.current) return
    answeredAtFirst.current = true
    port.current?.postMessage({ type: UI_ANSWERED, answer: ui.answer } satisfies UiAnsweredMessage)
  }, [ui.answered_at, ui.answer])

  const { width, height } = size ?? DEFAULT_SIZE[display]
  // One shown before keeps its size while it loads again.
  const keeps = shown || (size !== null && failed === null)
  return (
    <span
      ref={box}
      className={cx('chat-ui', `chat-ui--${display}`, !shown && 'chat-ui--loading')}
      style={keeps ? { width: display === 'inline' ? width : undefined, height } : undefined}
    >
      {!shown && (
        <span className="chat-ui-label">
          {label}
          {failed !== null && <span className="chat-ui-reason"> ({failed})</span>}
        </span>
      )}
      {near && (
        <iframe
          key="page"
          ref={iframe}
          className="chat-ui-page"
          name={name}
          title={`${ui.name} (${ui.package})`}
          src={packageUrl(ui.package, ui.path)}
          // Not read out or reached with the keyboard until it shows.
          inert={!shown}
        />
      )}
    </span>
  )
}

/** Why the frame's page is an error, if it is: an HTTP error, or an answer that isn't a page. */
function pageError(frame: HTMLIFrameElement): string | null {
  let page: Document | null
  try {
    page = frame.contentDocument
  } catch {
    page = null
  }
  if (!page) return 'its page isn’t one of its package'
  if (page.URL === 'about:blank') return null
  const [navigation] = (page.defaultView?.performance.getEntriesByType('navigation') ??
    []) as (PerformanceNavigationTiming & { responseStatus?: number })[]
  const status = navigation?.responseStatus ?? 0
  if (status < 400 && page.contentType === 'text/html') return null
  const said = page.contentType === 'text/html' ? '' : (page.body?.textContent ?? '').trim()
  const short = said.length > MAX_REASON_CHARS ? `${said.slice(0, MAX_REASON_CHARS)}…` : said.replace(/\.$/, '')
  return `its page didn’t load${short ? `: ${short}` : status >= 400 ? `: error ${status}` : ''}`
}
