import { useCallback, useEffect, useRef, useState } from 'react'
import { ApiError, downloadFile, errorMessage, fieldValue, type Field } from '../api'
import { copyValue } from '../clipboard'

/** How long a revealed value stays, in ms. */
const HIDE_AFTER = 30_000
const COPIED_FOR = 1_500

/**
 * A field in the chat. A secret's value is loaded only to reveal or copy it, and is dropped again
 * after a while and when the page is hidden (another tab, a locked phone). `path` is its entry's in
 * the API; `onGone` hears that the entry isn't there any more.
 */
export function useField(path: string, field: Field, onGone: () => void) {
  const [revealed, setRevealed] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [copied, setCopied] = useState(false)
  const [error, setError] = useState<string | null>(null)
  /** Goes up when the value is hidden, so one still on its way then isn't shown. */
  const hidden = useRef(0)

  const hide = useCallback(() => {
    hidden.current++
    setRevealed(null)
  }, [])

  useEffect(() => {
    const onHidden = () => {
      if (document.visibilityState === 'hidden') hide()
    }
    document.addEventListener('visibilitychange', onHidden)
    window.addEventListener('pagehide', hide)
    return () => {
      document.removeEventListener('visibilitychange', onHidden)
      window.removeEventListener('pagehide', hide)
    }
  }, [hide])

  useEffect(() => {
    if (revealed === null) return
    const timer = window.setTimeout(hide, HIDE_AFTER)
    return () => window.clearTimeout(timer)
  }, [revealed, hide])

  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(false), COPIED_FOR)
    return () => window.clearTimeout(timer)
  }, [copied])

  const run = async (action: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await action()
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) onGone()
      else setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return {
    /** What to show, null while it's hidden. */
    shown: field.kind === 'text' ? (field.value ?? '') : revealed,
    busy,
    copied,
    error,
    toggle: () => {
      if (revealed !== null) return hide()
      if (busy) return
      const before = hidden.current
      void run(async () => {
        const value = await fieldValue(path, field)
        if (hidden.current === before) setRevealed(value)
      })
    },
    copy: () => {
      if (busy) return
      // copyValue starts the copy before anything is awaited, for iOS (see clipboard.ts).
      void run(async () => {
        if (!(await copyValue(field.value ?? revealed ?? fieldValue(path, field)))) {
          throw new Error("couldn't copy it")
        }
        setCopied(true)
      })
    },
    download: () => {
      if (!busy) void run(() => downloadFile(path, field))
    },
  }
}
