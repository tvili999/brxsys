import { packageUrl } from '@brxsys/client'
import { useEffect, useRef } from 'react'
import { frameHost } from './session'

/**
 * Another package's page in an iframe filling its box: the environment's screen, or the agent's
 * chat. The page gets the signed-in user's token for its own package from here (the frame host
 * answers it for that package only, see @brxsys/client). A new `path` that differs only in its hash
 * (another session in the chat) doesn't reload the page: it follows the hash itself.
 */
export function Frame({ pkg, path, title }: { pkg: string; path: string; title: string }) {
  const frame = useRef<HTMLIFrameElement>(null)
  useEffect(() => frameHost.register(frame.current!, pkg), [pkg])
  return (
    <iframe
      ref={frame}
      className="frame"
      title={title}
      src={packageUrl(pkg, path)}
      allow="clipboard-read; clipboard-write; fullscreen"
      allowFullScreen
    />
  )
}
