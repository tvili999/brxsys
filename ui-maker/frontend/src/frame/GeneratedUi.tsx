import { cx } from '@brxsys/ui-kit'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { type Ask, frameDocument, SANDBOX } from './document'
import { watchStart } from './starting'

type Props = {
  html: string
  input: unknown
  styles: string
  /** What the user is asked for. With an answer in it, the UI shows that and can't be used. */
  ask?: Ask
  /** It's only there until another one takes its place. */
  inert?: boolean
  onStarted: () => void
  onBroken: (error: string) => void
  onError?: (error: string) => void
  /**
   * The UI gives an answer, which may be anything. `byUser` says whether they just did something in it.
   * Resolves to why it's refused, or to null when it's taken.
   */
  onSubmit?: (value: unknown, byUser: boolean) => Promise<string | null>
}

/** How soon after a Tab the focus is in the frame, in ms. */
const TAB_MS = 500

const theme = () => document.documentElement.dataset.theme ?? 'light'

/**
 * Runs a generated UI. This page has the user's session, so the code never runs in it, only in the
 * sandboxed frame, which has an origin of its own and no network. Give it a `key` for another UI.
 */
export function GeneratedUi({ html, input, styles, ask, inert, onStarted, onBroken, onError, onSubmit }: Props) {
  const frame = useRef<HTMLIFrameElement>(null)
  // Made once: another document would start the UI again.
  const [content] = useState(() => frameDocument({ html, input, ask, styles, theme: theme() }))
  const [height, setHeight] = useState<number | null>(null)
  const [started, setStarted] = useState(false)

  const latest = useRef({ onStarted, onBroken, onError, onSubmit })
  useEffect(() => {
    latest.current = { onStarted, onBroken, onError, onSubmit }
  })

  // Before the frame can send anything: the first port that comes is the runtime's, which sends it before the
  // generated code runs.
  useLayoutEffect(() => {
    let answers: MessagePort | null = null
    // Whether the user went into the frame with Tab: the UI's menu before it is where they come from.
    let tabbedAt = -Infinity
    let tabbedIn = false
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Tab') tabbedAt = performance.now()
    }
    const onLeave = () => (tabbedIn = performance.now() - tabbedAt < TAB_MS)
    const onReturn = () => (tabbedIn = false)
    /** The frame's runtime looked already whether it was a click or key press in the frame, not elsewhere. */
    const onAnswer = async ({ data }: MessageEvent<{ value: unknown; cameIn: boolean }>) => {
      const isInFrame = navigator.userActivation.isActive && document.activeElement === frame.current
      const refused = await latest.current.onSubmit?.(data.value, isInFrame && (data.cameIn || tabbedIn))
      if (refused) answers?.postMessage({ refused })
    }
    // The frame's origin is opaque, so there's no other address to send to. It gets nothing but this.
    const sendTheme = () => frame.current?.contentWindow?.postMessage({ type: 'theme', theme: theme() }, '*')
    const watch = watchStart({
      onStarted: () => {
        setStarted(true)
        sendTheme()
        latest.current.onStarted()
      },
      onHeight: setHeight,
      onBroken: (error) => latest.current.onBroken(error),
      onError: (error) => latest.current.onError?.(error),
    })
    const onMessage = (event: MessageEvent) => {
      if (event.source === null || event.source !== frame.current?.contentWindow) return
      if (!answers && event.ports.length > 0) {
        answers = event.ports[0]
        answers.onmessage = (event) => void onAnswer(event)
      }
      watch.hear(event.data)
    }
    const observer = new MutationObserver(sendTheme)
    window.addEventListener('message', onMessage)
    window.addEventListener('blur', onLeave)
    window.addEventListener('focus', onReturn)
    document.addEventListener('keydown', onKeyDown, true)
    observer.observe(document.documentElement, { attributeFilter: ['data-theme'] })
    return () => {
      watch.stop()
      answers?.close()
      window.removeEventListener('message', onMessage)
      window.removeEventListener('blur', onLeave)
      window.removeEventListener('focus', onReturn)
      document.removeEventListener('keydown', onKeyDown, true)
      observer.disconnect()
    }
  }, [])

  return (
    <iframe
      ref={frame}
      className={cx('generated-ui', !started && 'generated-ui--starting')}
      title="UI made to order"
      sandbox={SANDBOX}
      referrerPolicy="no-referrer"
      srcDoc={content}
      style={started && height !== null ? { height } : undefined}
      inert={!started || inert}
    />
  )
}
