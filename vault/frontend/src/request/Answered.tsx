import { useEffect, useState } from 'react'
import { api, ApiError, type RequestAnswer } from '../api'
import { formatExpiresAt } from '../time'

const REFRESH_EVERY = 30_000
/** How much of a temporary entry's name is shown: it's long, and random. */
const SHORT_NAME = 8

/** What's left of the form once it's answered, also after a reload: a line. */
export function Answered({ title, answer }: { title: string; answer: RequestAnswer | null }) {
  const [now, setNow] = useState(() => Date.now())
  const [gone, setGone] = useState(false)
  const entry = answer?.status === 'saved' ? answer.entry : null
  const expires = answer?.status === 'saved' ? answer.expires_at : undefined

  useEffect(() => {
    if (entry === null) return
    let cancelled = false
    // Without an answer it's taken to be there: it was saved.
    api('show', { method: 'POST', body: { entry } }).catch((err: unknown) => {
      if (!cancelled && err instanceof ApiError && err.status === 404) setGone(true)
    })
    return () => {
      cancelled = true
    }
  }, [entry])

  useEffect(() => {
    if (!expires) return
    const timer = window.setInterval(() => setNow(Date.now()), REFRESH_EVERY)
    return () => window.clearInterval(timer)
  }, [expires])

  const after = () => {
    if (expires && new Date(expires).getTime() <= now) return 'which has expired'
    if (gone) return expires ? 'which was deleted or kept under another name' : 'which isn’t in the vault any more'
    return expires ? `expires ${formatExpiresAt(expires, now)}` : 'shared with everyone'
  }

  return (
    <div className="request-line" role="status">
      <span className="show-quiet">{title}:</span>{' '}
      {entry === null ? (
        'Declined'
      ) : (
        <>
          Saved as <span className="bx-mono">{expires ? `${entry.slice(0, SHORT_NAME)}…` : entry}</span>, {after()}
        </>
      )}
    </div>
  )
}
