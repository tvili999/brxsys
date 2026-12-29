import { useEffect, useState } from 'react'

const inSeconds = (count: number) => `Sending in ${count} ${count === 1 ? 'second' : 'seconds'}`

/** In how long something is sent, by the clock of the events, or what it's `waiting` for. */
export function Countdown({ sendsAt, skew, waiting }: { sendsAt: number | null; skew: number; waiting: string }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 100)
    return () => window.clearInterval(timer)
  }, [])
  const left = sendsAt === null ? null : Math.ceil((sendsAt - now - skew) / 1000)
  return (
    <>
      <span aria-hidden>{left === null ? waiting : left > 0 ? inSeconds(Math.min(left, 3)) : 'Sending…'}</span>
      {/* Not every second. */}
      <span className="bx-visually-hidden" role="status">
        {left === null ? waiting : inSeconds(3)}
      </span>
    </>
  )
}
