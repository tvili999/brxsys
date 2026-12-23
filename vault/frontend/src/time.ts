const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

/** How long until something expires, to the nearest unit: `in less than a minute`, `in 12 min`, `in 23 hours`,
 * `in 6 days`. */
export function formatExpiresIn(iso: string, now: number): string {
  const left = new Date(iso).getTime() - now
  if (left < MINUTE) return 'in less than a minute'
  const minutes = Math.round(left / MINUTE)
  if (minutes < 60) return `in ${minutes} min`
  const hours = Math.round(left / HOUR)
  const [count, unit] = hours < 48 ? [hours, 'hour'] : [Math.round(left / DAY), 'day']
  return `in ${count} ${unit}${count === 1 ? '' : 's'}`
}

/** When something expires, as the user would say it: `today 14:30`, `tomorrow 14:30`, `Jan 31, 14:30`. */
export function formatExpiresAt(iso: string, now: number): string {
  const at = new Date(iso)
  const time = at.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
  const today = new Date(now)
  // By the calendar, as a day isn't always 24 hours.
  const isIn = (days: number) => {
    const day = new Date(today.getFullYear(), today.getMonth(), today.getDate() + days)
    return day.toDateString() === at.toDateString()
  }
  if (isIn(0)) return `today ${time}`
  if (isIn(1)) return `tomorrow ${time}`
  return `${at.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}, ${time}`
}
