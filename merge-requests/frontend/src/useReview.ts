import { useCallback, useEffect, useRef, useState } from 'react'
import { askAgain, openReview, type Outcome, type System } from './open'

/** How often to ask whether the merge request changed. */
const ASK_AGAIN_MS = 60_000

export type ReviewShown = { state: 'loading' } | Outcome

/**
 * The merge request at an address: opened, and asked for again while it's shown. Its state follows by
 * itself, but new changes wait for the user, who may be reading the old ones.
 */
export function useReview(system: System, address: string) {
  const [shown, setShown] = useState<ReviewShown>({ state: 'loading' })
  /** Whether there are newer changes than those shown. */
  const [outdated, setOutdated] = useState(false)
  const [updating, setUpdating] = useState(false)
  /** Counts the openings: only the last one's answer is taken. */
  const opening = useRef(0)

  const open = useCallback(async () => {
    const mine = ++opening.current
    const outcome = await openReview(system, address)
    if (mine !== opening.current) return
    setShown(outcome)
    setOutdated(false)
    setUpdating(false)
  }, [system, address])

  /** The answers on their way don't matter any more. */
  const forget = useCallback(() => {
    opening.current++
  }, [])

  useEffect(() => {
    void open()
    return forget
  }, [open, forget])

  const version = useRef<string | null>(null)
  useEffect(() => {
    version.current = shown.state === 'ready' ? shown.review.version : null
  }, [shown])

  const provider = shown.state === 'ready' ? shown.provider : null
  useEffect(() => {
    if (!provider) return
    const timer = setInterval(async () => {
      if (document.hidden) return
      const mine = opening.current
      const review = await askAgain(system, provider, address)
      if (!review || mine !== opening.current) return
      setShown((now) => {
        if (now.state !== 'ready') return now
        // The changes shown stay those of their version.
        return { ...now, review: { ...review, version: now.review.version } }
      })
      setOutdated(review.version !== version.current)
    }, ASK_AGAIN_MS)
    return () => clearInterval(timer)
  }, [system, address, provider])

  return {
    shown,
    outdated,
    updating,
    /** Opens it again from the start, after a failure or once an account is connected. */
    retry() {
      setShown({ state: 'loading' })
      void open()
    },
    /** Shows the newer changes, with the old ones there until they've come. */
    update() {
      setUpdating(true)
      void open()
    },
  }
}
