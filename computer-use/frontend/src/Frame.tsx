import { packageUrl } from '@brxsys/client'
import { useEffect, useRef, useState } from 'react'
import { frameHost } from './session'

/**
 * Another package's page in an iframe filling its box: the environment's screen, or the agent's
 * chat. The page gets the signed-in user's token for its own package from here (the frame host
 * answers it for that package only, see @brxsys/client).
 *
 * A new `path` moves the frame there in place of where it was (`location.replace`) rather than by
 * changing its `src`, which would add a history entry: Back would then move the frame, not the
 * page. One that differs only in its hash (another session in the chat) doesn't reload the page: it
 * follows the hash itself.
 */
export function Frame({ pkg, path, title }: { pkg: string; path: string; title: string }) {
  const frame = useRef<HTMLIFrameElement>(null)
  const url = packageUrl(pkg, path)
  const [initialUrl] = useState(url)
  const shown = useRef(url)
  useEffect(() => frameHost.register(frame.current!, pkg), [pkg])
  useEffect(() => {
    if (url === shown.current) return
    shown.current = url
    frame.current?.contentWindow?.location.replace(url)
  }, [url])
  return (
    <iframe
      ref={frame}
      className="frame"
      title={title}
      src={initialUrl}
      allow="clipboard-read; clipboard-write; fullscreen"
      allowFullScreen
    />
  )
}
