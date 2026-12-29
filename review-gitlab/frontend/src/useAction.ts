import { useRef, useState } from 'react'
import { messageOf } from './api'

/** Something the user started: whether it's still going on, and why it didn't work. */
export function useAction() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const running = useRef(false)

  /** Runs it, unless one is running already. */
  const run = async (action: () => Promise<void>) => {
    if (running.current) return
    running.current = true
    setBusy(true)
    setError(null)
    try {
      await action()
    } catch (err) {
      setError(messageOf(err))
    } finally {
      running.current = false
      setBusy(false)
    }
  }

  return { busy, error, run, clear: () => setError(null) }
}
