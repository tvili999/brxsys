import { useEffect, useMemo, useState } from 'react'
import { daysOf, entriesOf, filterEntries, shownEntries, SHOWN, type ActivityFilter } from './activity'
import { untilTomorrow } from './times'
import type { LoadedTask } from './useTask'

/** The Activity tab's viewmodel: the task's history as entries, the filter, and how far back it's shown. */
export function useActivity({ task, history, runs, columns, loadOlder }: LoadedTask, me: string | null, open: boolean) {
  const [filter, setFilter] = useState<ActivityFilter>('all')
  /** The entry that older ones were opened up to. */
  const [since, setSince] = useState<number | null>(null)
  /** How many entries to show once enough are loaded. An object, so that asking for as many again is seen as new. */
  const [wanted, setWanted] = useState<{ count: number } | null>(null)
  const now = useToday(open)

  const { attachments } = task
  const all = useMemo(() => entriesOf(history.events, { runs, columns, attachments, me }), [history, runs, columns, attachments, me])
  const entries = filterEntries(all, filter)
  const shown = shownEntries(entries, since)

  // A page of events may have few entries of the filter, or none: goes on until there are enough.
  useEffect(() => {
    if (wanted === null) return
    if (entries.length >= wanted.count || !history.more) {
      const last = entries.slice(0, wanted.count).at(-1)
      if (last) setSince(last.id)
      setWanted(null)
      return
    }
    let live = true
    void loadOlder().then((worked) => live && !worked && setWanted(null))
    return () => {
      live = false
    }
  }, [wanted, history]) // eslint-disable-line react-hooks/exhaustive-deps

  return {
    filter,
    pickFilter: (next: ActivityFilter) => {
      setFilter(next)
      setSince(null)
      setWanted(null)
    },
    /** How many entries a filter has, as far as they're known: `12`, or `200+` while there may be more. */
    count: (of: ActivityFilter) => `${filterEntries(all, of).length}${history.more ? '+' : ''}`,
    days: daysOf(shown, now),
    now,
    /** How many older entries "Show older" shows; null while only the server knows. */
    older: history.more && entries.length < shown.length + SHOWN ? null : Math.min(SHOWN, entries.length - shown.length),
    /** The server may have more than what's loaded. */
    more: history.more,
    loading: wanted !== null,
    showOlder: () => setWanted((asked) => asked ?? { count: shown.length + SHOWN }),
  }
}

export type TaskActivity = ReturnType<typeof useActivity>

/** The time now, as far as days go: it changes at midnight, while `active`. */
function useToday(active: boolean) {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    if (!active) return
    let timer: ReturnType<typeof setTimeout>
    const tick = () => {
      const date = new Date()
      setNow(date)
      // A little after it, as timers can be early.
      timer = setTimeout(tick, untilTomorrow(date) + 1000)
    }
    tick()
    return () => clearTimeout(timer)
  }, [active])
  return now
}
