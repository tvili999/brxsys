const MINUTE = 60_000
const HOUR = 60 * MINUTE

/** Midnight at the start of the day `days` before the one of `date`. */
const dayStart = (date: Date, days = 0) => new Date(date.getFullYear(), date.getMonth(), date.getDate() - days).getTime()

/** A time of the day: `14:02`. */
export function formatTime(at: string): string {
  const date = new Date(at)
  return Number.isNaN(date.getTime()) ? '--:--' : date.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
}

/**
 * The day of a moment: `Today`, `Yesterday`, `Monday` within a week, then `12 Dec`, with the year when it's another.
 * What's ahead of the viewer's clock is today's too: the server's may be a little ahead.
 */
export function formatDay(at: string, now = new Date()): string {
  const date = new Date(at)
  if (Number.isNaN(date.getTime())) return 'Unknown date'
  if (date.getTime() >= dayStart(now)) return 'Today'
  if (date.getTime() >= dayStart(now, 1)) return 'Yesterday'
  if (date.getTime() >= dayStart(now, 6)) return date.toLocaleDateString(undefined, { weekday: 'long' })
  const year = date.getFullYear() === now.getFullYear() ? undefined : 'numeric'
  return date.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year })
}

/** Whether two moments are on the same day where the viewer is. */
export const sameDay = (a: string, b: string) => dayStart(new Date(a)) === dayStart(new Date(b))

/** How long until the next day starts, in milliseconds. */
export const untilTomorrow = (now: Date) => dayStart(now, -1) - now.getTime()

/** A moment by its day: `Today 14:02`, `Yesterday 16:40`, `Monday 10:50` within a week, then `12 Dec 10:50`. */
export const formatMoment = (at: string, now = new Date()) => `${formatDay(at, now)} ${formatTime(at)}`

/** How long something took: `40 s`, `18 min`, `1 h 5 min`. */
export function formatDuration(from: string, to: string): string {
  const ms = Math.max(0, Date.parse(to) - Date.parse(from))
  if (ms < MINUTE) return `${Math.floor(ms / 1000)} s`
  const minutes = Math.floor((ms % HOUR) / MINUTE)
  if (ms < HOUR) return `${minutes} min`
  return `${Math.floor(ms / HOUR)} h${minutes ? ` ${minutes} min` : ''}`
}
