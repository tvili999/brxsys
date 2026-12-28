import { MODAL_ERROR, packageUrl, showsPackage, TASK_VIEW_FRAME_NAME, type ModalOpenAnswer, type ModalOpenRequest } from '@brxsys/client'
import { Button, EmptyState } from '@brxsys/ui-kit'
import { RefreshCw, TriangleAlert } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'
import type { PackageView, TaskDetail } from '../api'
import { frameHost } from '../session'
import { createViewHost } from './viewHost'
import { contextFor } from './views'

/** How often to look whether the page is there, before its `load`, which waits for all its images. */
const POLL_MS = 100
/** After this long, a page that's still loading gets a retry. */
const SLOW_MS = 15_000
const MAX_ERROR_CHARS = 300

type State = { state: 'loading'; slow: boolean } | { state: 'shown' } | { state: 'failed'; error: string }

let frames = 0

/**
 * Another package's page in a tab of the task. It acts as the signed-in user in its own package, and
 * hears from here which task it's in (see kanban/task-view-api).
 */
export function ViewFrame({ view, task }: { view: PackageView; task: TaskDetail }) {
  const { package: pkg, title } = view
  const frame = useRef<HTMLIFrameElement>(null)
  const host = useRef<ReturnType<typeof createViewHost> | null>(null)
  const [name] = useState(() => `${TASK_VIEW_FRAME_NAME}-${++frames}`)
  // The page stays when its package lists another path: it may have something written in it.
  const [{ attempt, src }, setPage] = useState({ attempt: 0, src: packageUrl(pkg, view.path) })
  const [shown, setShown] = useState<State>({ state: 'loading', slow: false })
  const context = contextFor(view, task)
  const latest = useRef(context)

  useEffect(() => {
    latest.current = context
    host.current?.show(context)
  })

  useEffect(() => {
    const element = frame.current
    if (!element) return
    const unregister = frameHost.register(element, pkg)
    const answers = createViewHost(latest.current, passToShell)
    host.current = answers
    const onMessage = (event: MessageEvent) => {
      const page = element.contentWindow
      if (!page || event.source !== page || event.origin !== window.location.origin) return
      // A frame that went elsewhere isn't told about the task.
      if (showsPackage(page, pkg)) answers.take(event.data, event.ports[0])
    }
    const look = () => {
      const found = lookAt(element, pkg)
      if (!found) return
      clearInterval(poll)
      clearTimeout(slow)
      setShown(found)
    }
    const poll = setInterval(look, POLL_MS)
    const slow = setTimeout(() => setShown({ state: 'loading', slow: true }), SLOW_MS)
    // Also when the page goes on to another one.
    element.addEventListener('load', look)
    window.addEventListener('message', onMessage)
    return () => {
      clearInterval(poll)
      clearTimeout(slow)
      element.removeEventListener('load', look)
      window.removeEventListener('message', onMessage)
      unregister()
      answers.close()
      host.current = null
    }
  }, [attempt, pkg])

  const retry = () => {
    setShown({ state: 'loading', slow: false })
    setPage({ attempt: attempt + 1, src: packageUrl(pkg, view.path) })
  }
  const retryButton = (
    <Button size="sm" icon={<RefreshCw />} onClick={retry}>
      Retry
    </Button>
  )

  return (
    <div className="view-frame" aria-busy={shown.state === 'loading'}>
      {shown.state === 'failed' ? (
        <EmptyState icon={<TriangleAlert />} title={`“${title}” didn’t load`} description={shown.error} action={retryButton} />
      ) : (
        <iframe
          key={attempt}
          ref={frame}
          name={name}
          title={title}
          src={src}
          allow="clipboard-read; clipboard-write; fullscreen"
        />
      )}
      {shown.state === 'loading' && (
        <div className="view-frame-cover">
          <span className="bx-spinner" role="status" aria-label={`Loading ${title}`} />
          {shown.slow && (
            <>
              <span>“{title}” is taking long to load.</span>
              {retryButton}
            </>
          )}
        </div>
      )}
    </div>
  )
}

/** The shell opens modals only for the frames it shows itself. It checks the request. */
function passToShell(request: ModalOpenRequest, port: MessagePort) {
  if (window.parent !== window) return window.parent.postMessage(request, window.location.origin, [port])
  port.postMessage({ type: MODAL_ERROR, id: request.id, error: 'the kanban is not shown in the shell' } satisfies ModalOpenAnswer)
}

/** Whether the frame has a page of its package, or why not. Null while it's on the way. */
function lookAt(element: HTMLIFrameElement, pkg: string): State | null {
  // Null for another origin's.
  const page = element.contentDocument
  // Before it's there, the frame has an empty page.
  if (page && (page.URL === 'about:blank' || page.readyState === 'loading')) return null
  if (!page || !showsPackage(element.contentWindow!, pkg)) return { state: 'failed', error: `It led to a page that isn’t from ${pkg}.` }
  const [navigation] = page.defaultView!.performance.getEntriesByType('navigation') as (PerformanceNavigationTiming & {
    responseStatus?: number
  })[]
  const status = navigation?.responseStatus ?? 0
  const isPage = page.contentType === 'text/html' || page.contentType === 'application/xhtml+xml'
  if (status < 400 && isPage) return { state: 'shown' }
  const said = isPage ? '' : (page.body?.textContent ?? '').trim().slice(0, MAX_ERROR_CHARS)
  const what = status >= 400 ? `${pkg} answered ${status}` : `${pkg} didn’t answer with a page`
  return { state: 'failed', error: said ? `${what}: ${said}` : `${what}.` }
}
