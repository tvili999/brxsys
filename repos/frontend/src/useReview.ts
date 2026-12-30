import { useCallback, useEffect, useRef, useState } from 'react'
import { rememberPlace } from './keepPlace'
import { askAgain, openReview, type Known, type Outcome, type System } from './open'
import { ASK_AGAIN_MS, useWhileVisible } from './useWhileVisible'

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
  const isUpdating = useRef(false)

  const open = useCallback(async () => {
    const mine = ++opening.current
    const outcome = await openReview(system, address)
    if (mine !== opening.current) return
    setShown((now) => {
      // The same provider stays the same object: what's being sent to it goes on.
      const same = now.state === 'ready' && outcome.state === 'ready' && JSON.stringify(now.provider) === JSON.stringify(outcome.provider)
      return same ? { ...outcome, provider: now.provider } : outcome
    })
    setOutdated(false)
    setUpdating(false)
    isUpdating.current = false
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
  const lookAgain = useCallback(async () => {
    if (!provider || isUpdating.current) return
    const mine = opening.current
    const review = await askAgain(system, provider, address)
    if (!review || mine !== opening.current) return
    // The offer of the new changes comes in above them.
    rememberPlace()
    setShown((now) => {
      if (now.state !== 'ready') return now
      // The changes shown stay those of their version.
      return { ...now, review: { ...review, version: now.review.version } }
    })
    setOutdated(review.version !== version.current)
  }, [system, provider, address])
  useWhileVisible(ASK_AGAIN_MS, lookAgain)

  const update = useCallback(() => {
    setUpdating(true)
    isUpdating.current = true
    void open()
  }, [open])

  return {
    shown,
    outdated,
    updating,
    /** Opens it again from the start, after a failure or once an account is connected. */
    retry() {
      setShown({ state: 'loading' })
      void open()
    },
    /** Shows the provider's page to connect an account, e.g. when it didn't take a comment without. */
    connect(provider: Known, page: string) {
      forget()
      setShown({ state: 'connect', provider, page })
    },
    /** Shows the newer changes, with the old ones there until they've come. */
    update,
    lookAgain,
  }
}
