import { useMemo, useState } from 'react'
import type { Entry } from '../api'

const NONE: ReadonlySet<string> = new Set()

export function useSelection(entries: Entry[] | null) {
  const [ids, setIds] = useState(NONE)
  const selected = useMemo(() => (entries ?? []).filter(({ id }) => ids.has(id)), [entries, ids])

  return {
    selected,
    has: (entry: Entry) => ids.has(entry.id),
    toggle: (entry: Entry) =>
      setIds((ids) => {
        const next = new Set(ids)
        if (!next.delete(entry.id)) next.add(entry.id)
        return next
      }),
    clear: () => setIds(NONE),
  }
}

export type Selection = ReturnType<typeof useSelection>
