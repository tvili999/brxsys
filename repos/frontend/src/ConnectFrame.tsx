import { useEffect, useRef } from 'react'
import { frameHost } from './session'

/** What the provider's page says once the account is connected (see ../../provider-api). */
const CONNECTED = 'brxsys-review:connected'

/** The provider's own page to connect an account, in the viewer's place. */
export function ConnectFrame({ pkg, name, page, onConnected }: { pkg: string; name: string; page: string; onConnected: () => void }) {
  const frame = useRef<HTMLIFrameElement>(null)
  const latest = useRef(onConnected)
  useEffect(() => {
    latest.current = onConnected
  })

  useEffect(() => frameHost.register(frame.current!, pkg), [pkg])

  useEffect(() => {
    const listen = (event: MessageEvent) => {
      if (event.origin !== window.location.origin || event.source !== frame.current?.contentWindow) return
      if ((event.data as { type?: unknown } | null)?.type === CONNECTED) latest.current()
    }
    window.addEventListener('message', listen)
    return () => window.removeEventListener('message', listen)
  }, [])

  return <iframe ref={frame} className="connect-frame" title={`Connect your account: ${name}`} src={page} allow="clipboard-read; clipboard-write" />
}
