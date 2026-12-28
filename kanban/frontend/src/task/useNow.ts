import { useEffect, useState } from 'react'

/** The time now, going on while `active`. */
export function useNow(active: boolean) {
  const [now, setNow] = useState(() => new Date().toISOString())
  useEffect(() => {
    if (!active) return
    const tick = () => setNow(new Date().toISOString())
    tick()
    const timer = setInterval(tick, 1000)
    return () => clearInterval(timer)
  }, [active])
  return now
}
