import { useEffect, useRef, useState } from 'react'

type Options = {
  /** The column the task is in. */
  column: number
  /** Starts the run; says whether it worked. */
  run: () => Promise<boolean>
  /** It's been answered, and what was asked with is gone. */
  onAnswer: (started: boolean) => void
}

/** Running a column's automation again: asking first, then starting it. */
export function useRunAgain({ column, run, onAnswer }: Options) {
  /** The column asked about: moved to another meanwhile, the task isn't run there unasked. */
  const [asked, setAsked] = useState<number | null>(null)
  const [starting, setStarting] = useState(false)
  const shown = useRef(false)
  useEffect(() => {
    shown.current = true
    return () => {
      shown.current = false
    }
  }, [])

  const start = async () => {
    setAsked(null)
    setStarting(true)
    const started = await run()
    // Another tab or task was opened meanwhile: it stays.
    if (!shown.current) return
    setStarting(false)
    onAnswer(started)
  }
  return { asking: asked === column, ask: () => setAsked(column), cancel: () => setAsked(null), starting, start }
}
