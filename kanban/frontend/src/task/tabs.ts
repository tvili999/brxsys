import type { Run } from '../api'
import { TABS, type Tab } from '../route'

/** The tab a key goes to from `current`, as tabs work: round with the arrows, or to an end. Null
 * for other keys. */
export function tabForKey(current: Tab, key: string): Tab | null {
  const at = TABS.indexOf(current)
  if (key === 'ArrowRight') return TABS[(at + 1) % TABS.length]
  if (key === 'ArrowLeft') return TABS[(at + TABS.length - 1) % TABS.length]
  if (key === 'Home') return TABS[0]
  if (key === 'End') return TABS[TABS.length - 1]
  return null
}

/** What the Execution tab's dot says of the latest run (they're listed newest first), if anything.
 * A run whose step waits is still running. */
export function runDot(runs: Pick<Run, 'status'>[]) {
  const status = runs[0]?.status
  if (status === 'running') return { tone: 'blue', label: 'running' } as const
  if (status === 'failed') return { tone: 'rose', label: 'failed' } as const
  return null
}
