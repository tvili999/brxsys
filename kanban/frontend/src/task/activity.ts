import type { BoardEvent } from '../api'
import { entryOf, stepEvent, type Entry, type EntryGroup, type Known } from './entry'
import { formatDay, sameDay } from './times'

export type ActivityFilter = 'all' | EntryGroup

const isStepEnd = (what: string | null) => what === 'succeeded' || what === 'failed' || what === 'unstarted'

/**
 * The entries of a task's events, both newest first. A step's start and end are one, and so are the
 * files one user attached in a row and the two events of a move between boards. Comments are left
 * out: they have a tab of their own.
 */
export function entriesOf(events: BoardEvent[], known: Known): Entry[] {
  const ended = new Set<unknown>()
  const entries: Entry[] = []
  /** The files of the last entry, while more may join them. */
  let files: { event: BoardEvent; count: number } | null = null
  let before: BoardEvent | null = null

  for (const event of events) {
    if (event.kind.startsWith('comment.')) continue
    const newer = before
    before = event
    if (newer && isSameMove(newer, event)) continue
    if (event.kind === 'run.step') {
      const step = event.data?.step_id
      const what = stepEvent(event)
      if (isStepEnd(what)) ended.add(step)
      // Its end, which came later, is there already.
      if (what === 'started' && ended.has(step)) continue
    }
    if (event.kind === 'attachment.created') {
      if (files && isSameHand(files.event, event)) {
        files.count += 1
        Object.assign(entries[entries.length - 1], { look: 'attached', text: ` attached ${files.count} files` })
        continue
      }
      files = { event, count: 1 }
    } else files = null
    entries.push(entryOf(event, known))
  }
  return entries
}

/** The other event of a move between boards: both are recorded at once, one for each board. */
function isSameMove(a: BoardEvent, b: BoardEvent): boolean {
  if (a.kind !== 'task.moved' || b.kind !== 'task.moved' || a.id !== b.id + 1) return false
  const same = (key: string) => a.data?.[key] === b.data?.[key]
  return a.data?.from_board !== a.data?.to_board && same('from_column') && same('to_column') && a.board_id !== b.board_id
}

/** Whether two events are the same user's, through the same session if any, on the same day. */
const isSameHand = (a: BoardEvent, b: BoardEvent) =>
  a.actor === b.actor && a.data?.via === b.data?.via && a.data?.session === b.data?.session && sameDay(a.at, b.at)

/** The entries of a filter. */
export const filterEntries = (entries: Entry[], filter: ActivityFilter) =>
  filter === 'all' ? entries : entries.filter((entry) => entry.group === filter)

/** How many entries are shown at first, and how many more each time. */
export const SHOWN = 30

/** The entries shown: the first ones, or everything since the entry that older ones were opened up
 * to, so that new entries don't push those out again. */
export const shownEntries = (entries: Entry[], since: number | null) =>
  since === null ? entries.slice(0, SHOWN) : entries.filter((entry) => entry.id >= since)

/** The entries by day, both newest first, each day once. */
export function daysOf(entries: Entry[], now: Date): { day: string; entries: Entry[] }[] {
  const days = new Map<string, Entry[]>()
  for (const entry of entries) {
    const day = formatDay(entry.at, now)
    const same = days.get(day)
    if (same) same.push(entry)
    else days.set(day, [entry])
  }
  return [...days].map(([day, entries]) => ({ day, entries }))
}
