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
