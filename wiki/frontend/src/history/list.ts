import type { VersionSummary } from '../api'

/** How many changes are loaded at a time. */
export const PART = 50

/** Whether there are changes before those loaded: the first of every page is its creation. */
export const hasOlder = (versions: VersionSummary[]) => versions.length > 0 && versions.at(-1)!.kind !== 'create'

/**
 * The list with its newest part loaded again. What was loaded below that stays, unless so much
 * happened that there's a gap between the two.
 */
export function withNewest(old: VersionSummary[], newest: VersionSummary[]): VersionSummary[] {
  const end = newest.at(-1)?.version ?? 0
  const meets = old.some(({ version }) => newest.some((fresh) => fresh.version === version))
  return meets ? [...newest, ...old.filter(({ version }) => version < end)] : newest
}

/**
 * The change that's picked. While someone types, their last change gets a higher number with every
 * save: one that's no longer there is the next one above it.
 */
export function pickedOf(versions: VersionSummary[], picked: number | null): VersionSummary | undefined {
  return (picked === null ? undefined : versions.findLast(({ version }) => version >= picked)) ?? versions[0]
}

/** When a change was made, short: the time today, "Yesterday", else the day. */
export function shortDate(date: string, now = new Date()): string {
  const time = new Date(date)
  const midnight = (daysAgo: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - daysAgo)
  if (time >= midnight(0)) return time.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
  if (time >= midnight(1)) return 'Yesterday'
  const year = time.getFullYear() === now.getFullYear() ? undefined : 'numeric'
  return time.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year })
}
