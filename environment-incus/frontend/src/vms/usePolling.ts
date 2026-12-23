import { useCallback, useEffect, useState } from 'react'
import { ApiError, errorMessage } from '../api'

/** Loads `load` now and every `intervalMs`, so changes in the background (a VM booting) show up.
 * `missing` is set while it answers 404. */
export function usePolling<T>(load: () => Promise<T>, intervalMs: number) {
  const [data, setData] = useState<T | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [missing, setMissing] = useState(false)
  const [reloads, setReloads] = useState(0)
  const reload = useCallback(() => setReloads((count) => count + 1), [])

  useEffect(() => {
    let cancelled = false
    const fetchIt = async () => {
      try {
        const next = await load()
        if (cancelled) return
        setData(next)
        setError(null)
        // It's there (again), e.g. made after a page waiting for it was opened.
        setMissing(false)
      } catch (err) {
        if (cancelled) return
        if (err instanceof ApiError && err.status === 404) setMissing(true)
        else setError(errorMessage(err))
      }
    }
    void fetchIt()
    const timer = window.setInterval(() => void fetchIt(), intervalMs)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [load, intervalMs, reloads])

  return { data, setData, error, missing, reload }
}
