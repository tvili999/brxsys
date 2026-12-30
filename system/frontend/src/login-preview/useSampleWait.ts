import { useCallback, useEffect, useRef } from 'react'

const SAMPLE_WAIT_MS = 1500

export function useSampleWait() {
  const timers = useRef(new Set<number>())

  useEffect(() => {
    const running = timers.current
    return () => running.forEach((timer) => window.clearTimeout(timer))
  }, [])

  return useCallback(
    () =>
      new Promise<void>((resolve) => {
        timers.current.add(window.setTimeout(resolve, SAMPLE_WAIT_MS))
      }),
    [],
  )
}
