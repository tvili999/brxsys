import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api, type ContextSize, type Fold } from '../api'
import type { FoldsInfo } from './folds'

/**
 * The folded parts of the session shown, loaded again when it changes: a message, its run starting or
 * ending, or the run folding something (`folded`, the newest fold's number). `onContext` hears how full
 * its context is after one is unfolded.
 */
export function useFolds(
  session: number | null,
  { updatedAt, running, folded }: { updatedAt: string | undefined; running: boolean; folded: number | null },
  onContext: (session: number, context: ContextSize) => void,
): FoldsInfo | null {
  const [loaded, setLoaded] = useState<{ session: number; folds: Fold[] } | null>(null)
  /** The last request: an earlier one's answer is out of date. */
  const asked = useRef(0)

  const load = useCallback((session: number) => {
    const request = ++asked.current
    return api.folds(session).then(
      ({ folds }) => {
        if (asked.current === request) setLoaded({ session, folds })
      },
      // Tried again with the session's next change.
      () => {},
    )
  }, [])

  useEffect(() => {
    if (session !== null) void load(session)
  }, [session, updatedAt, running, folded, load])

  const heard = useRef(onContext)
  useEffect(() => {
    heard.current = onContext
  })

  const folds = loaded !== null && loaded.session === session ? loaded.folds : null
  return useMemo(() => {
    if (session === null || folds === null) return null
    return {
      folds,
      onUnfold: async (number) => {
        try {
          heard.current(session, await api.unfold(session, number))
        } finally {
          // Also when it's refused: it may have been unfolded on another page.
          await load(session)
        }
      },
    }
  }, [session, folds, load])
}
