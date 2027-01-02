import { cx } from '@brxsys/ui-kit'
import { useEffect, useRef, useState } from 'react'
import { frameDocument, SANDBOX } from './document'
import { watchStart } from './starting'

type Props = {
  html: string
  input: unknown
  styles: string
  onStarted: () => void
  onBroken: (error: string) => void
  onError: (error: string) => void
}

const theme = () => document.documentElement.dataset.theme ?? 'light'

/**
 * Runs a generated UI. This page has the user's session, so the code never runs in it, only in the
 * sandboxed frame, which has an origin of its own and no network. Give it a `key` for another UI.
 */
export function GeneratedUi({ html, input, styles, onStarted, onBroken, onError }: Props) {
  const frame = useRef<HTMLIFrameElement>(null)
  // Made once: another document would start the UI again.
  const [content] = useState(() => frameDocument({ html, input, styles, theme: theme() }))
  const [height, setHeight] = useState<number | null>(null)
  const [started, setStarted] = useState(false)

  const latest = useRef({ onStarted, onBroken, onError })
  useEffect(() => {
    latest.current = { onStarted, onBroken, onError }
  })

  useEffect(() => {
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
      onError: (error) => latest.current.onError(error),
    })
    const onMessage = (event: MessageEvent) => {
      if (event.source !== null && event.source === frame.current?.contentWindow) watch.hear(event.data)
    }
    const observer = new MutationObserver(sendTheme)
    window.addEventListener('message', onMessage)
    observer.observe(document.documentElement, { attributeFilter: ['data-theme'] })
    return () => {
      watch.stop()
      window.removeEventListener('message', onMessage)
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
      inert={!started}
    />
  )
}
