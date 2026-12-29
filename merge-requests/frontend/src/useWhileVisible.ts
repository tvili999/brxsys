import { useEffect, useRef } from 'react'

/** How often to ask for what's new. */
export const ASK_AGAIN_MS = 30_000
/** Coming back to the page asks at once, unless it was asked just now. */
const JUST_NOW_MS = 3_000

type Page = Pick<Document, 'hidden' | 'addEventListener' | 'removeEventListener'>

/**
 * Calls it regularly while the page is in sight, and when the user comes back to it, but not again
 * before what it returned is done. Returns what ends that.
 */
export function whileVisible(everyMs: number, call: () => unknown, page: Page = document) {
  let last = Date.now()
  let pending = false
  const ask = () => {
    if (page.hidden || pending) return
    last = Date.now()
    pending = true
    void Promise.resolve(call()).finally(() => (pending = false))
  }
  const back = () => {
    if (Date.now() - last > JUST_NOW_MS) ask()
  }
  const timer = setInterval(ask, everyMs)
  page.addEventListener('visibilitychange', back)
  return () => {
    clearInterval(timer)
    page.removeEventListener('visibilitychange', back)
  }
}

/** See `whileVisible`. */
export function useWhileVisible(everyMs: number, call: () => unknown) {
  const latest = useRef(call)
  useEffect(() => {
    latest.current = call
  })
  useEffect(() => whileVisible(everyMs, () => latest.current()), [everyMs])
}
