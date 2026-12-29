const MINUTE = 60_000
const HOUR = 60 * MINUTE

/** Midnight at the start of the day `days` before the one of `date`. */
const dayStart = (date: Date, days = 0) => new Date(date.getFullYear(), date.getMonth(), date.getDate() - days).getTime()

/** A time of the day: `14:02`. */
export const formatTime = (at: string) => new Date(at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })

/** A moment by its day: `Today 14:02`, `Yesterday 16:40`, `Monday 10:50` within a week, then `12 Dec 10:50`. */
export function formatMoment(at: string, now = new Date()): string {
  const date = new Date(at)
  const day = () => {
    if (date.getTime() >= dayStart(now)) return 'Today'
    if (date.getTime() >= dayStart(now, 1)) return 'Yesterday'
    if (date.getTime() >= dayStart(now, 6)) return date.toLocaleDateString(undefined, { weekday: 'long' })
    const year = date.getFullYear() === now.getFullYear() ? undefined : 'numeric'
    return date.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year })
  }
  return `${day()} ${formatTime(at)}`
}

/** How long something took: `40 s`, `18 min`, `1 h 5 min`. */
export function formatDuration(from: string, to: string): string {
  const ms = Math.max(0, Date.parse(to) - Date.parse(from))
  if (ms < MINUTE) return `${Math.floor(ms / 1000)} s`
  const minutes = Math.floor((ms % HOUR) / MINUTE)
  if (ms < HOUR) return `${minutes} min`
  return `${Math.floor(ms / HOUR)} h${minutes ? ` ${minutes} min` : ''}`
}
