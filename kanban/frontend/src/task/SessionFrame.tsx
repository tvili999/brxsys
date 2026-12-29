import { packageUrl } from '@brxsys/client'
import { useEffect, useRef, useState } from 'react'
import { frameHost } from '../session'

/**
 * A session of an agent package, as that package's own page. The page gets the signed-in user's
 * token from here (the frame host answers it for that package only, see @brxsys/client).
 *
 * Another `session` moves the frame there in place of where it was (`location.replace`) rather than
 * by changing its `src`, which would add a history entry: Back would then go through the sessions
 * instead of leaving the task. Only the hash differs, so the page follows it without reloading.
 * Another `agent` needs another frame: give it as the `key`.
 */
export function SessionFrame({ agent, session, title }: { agent: string; session: number; title: string }) {
  const frame = useRef<HTMLIFrameElement>(null)
  const url = packageUrl(agent, `/embed#${session}`)
  const [initialUrl] = useState(url)
  const shown = useRef(url)
  useEffect(() => frameHost.register(frame.current!, agent), [agent])
  useEffect(() => {
    if (url === shown.current) return
    shown.current = url
    frame.current?.contentWindow?.location.replace(url)
  }, [url])
  return (
    <iframe
      ref={frame}
      className="step-frame"
      title={title}
      src={initialUrl}
      allow="clipboard-read; clipboard-write; fullscreen"
      allowFullScreen
    />
  )
}
