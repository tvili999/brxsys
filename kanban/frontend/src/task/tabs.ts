import type { Run } from '../api'
import type { Tab } from '../route'

/** The place a key goes to from `at` among `count` tabs, as tabs work: round with the arrows, or to
 * an end. Null for other keys. */
export function placeForKey(at: number, count: number, key: string): number | null {
  if (key === 'ArrowRight') return (at + 1) % count
  if (key === 'ArrowLeft') return (at + count - 1) % count
  if (key === 'Home') return 0
  if (key === 'End') return count - 1
  return null
}

/** The one of the task's `tabs` a key goes to from `current`, if any. */
export function tabForKey(tabs: Tab[], current: Tab, key: string): Tab | null {
  const next = placeForKey(tabs.indexOf(current), tabs.length, key)
  return next === null ? null : tabs[next]
}

/** What the Execution tab's dot says of the latest run (they're listed newest first), if anything.
 * A run whose step waits is still running. */
export function runDot(runs: Pick<Run, 'status'>[]) {
  const status = runs[0]?.status
  if (status === 'running') return { tone: 'blue', label: 'running' } as const
  if (status === 'failed') return { tone: 'rose', label: 'failed' } as const
  return null
}
