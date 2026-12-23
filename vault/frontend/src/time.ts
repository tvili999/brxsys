const MINUTE = 60_000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

/** How long until something expires: `in less than a minute`, `in 12 min`, `in 23 hours`, `in 6 days`. */
export function formatExpiresIn(iso: string, now: number): string {
  const left = new Date(iso).getTime() - now
  if (left < MINUTE) return 'in less than a minute'
  if (left < HOUR) return `in ${Math.floor(left / MINUTE)} min`
  const [count, unit] = left < 2 * DAY ? [Math.floor(left / HOUR), 'hour'] : [Math.floor(left / DAY), 'day']
  return `in ${count} ${unit}${count === 1 ? '' : 's'}`
}
