/**
 * What the user is looking at, over all of the agent's pages in this browser: a page in the current
 * tab of a window is visible, and a chat page shows a session, or two with a subagent's beside it.
 * Each visible page holds shared Web Locks that say so, which the browser lets go of when the page
 * closes or crashes. Without Web Locks (an insecure origin) a page only knows about itself.
 */

const VISIBLE = 'agent-visible'
const showing = (session: number) => `agent-showing:${session}`

const lockManager = () => (navigator as Navigator & { locks?: LockManager }).locks
const visible = () => document.visibilityState === 'visible'

/** The sessions this page shows, whether or not the page is visible. */
const shown = new Set<number>()

/** Holds a shared lock until the returned function is called. */
function hold(name: string): () => void {
  let release = () => {}
  const released = new Promise<void>((resolve) => {
    release = resolve
  })
  // Refused (e.g. an opaque origin): the page then only knows about itself.
  lockManager()
    ?.request(name, { mode: 'shared' }, () => released)
    .catch(() => {})
  return release
}

/** Holds a shared lock whenever the page is visible, until the returned function is called. */
function holdWhileVisible(name: string): () => void {
  let release: (() => void) | null = null
  const update = () => {
    if (visible()) release ??= hold(name)
    else {
      release?.()
      release = null
    }
  }
  update()
  document.addEventListener('visibilitychange', update)
  return () => {
    document.removeEventListener('visibilitychange', update)
    release?.()
  }
}

/** Tells the agent's pages while this one is visible, whatever it shows. Returns how to stop. */
export const announcePage = (): (() => void) => holdWhileVisible(VISIBLE)

/** Tells the agent's pages that this one shows a session, while it's visible. Returns how to stop. */
export function announceSession(session: number): () => void {
  shown.add(session)
  const stop = holdWhileVisible(showing(session))
  return () => {
    shown.delete(session)
    stop()
  }
}

/** What of the user's attention a session has now: `session` when a visible page shows it, `app`
 * when only other pages of the agent are visible, null when none is. */
export async function attention(session: number): Promise<'session' | 'app' | null> {
  if (visible() && shown.has(session)) return 'session'
  let held: string[] = []
  try {
    held = ((await lockManager()?.query())?.held ?? []).map((lock) => lock.name ?? '')
  } catch {
    // As without locks.
  }
  if (held.includes(showing(session))) return 'session'
  return visible() || held.includes(VISIBLE) ? 'app' : null
}
