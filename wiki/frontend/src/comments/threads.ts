import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type Thread } from '../api'

/** Who shows threads, told when a page's comments changed; null when any may have. */
const watchers = new Set<(page: number | null) => void>()

export function commentsChanged(page: number | null) {
  for (const watcher of watchers) watcher(page)
}

/** A page's threads, resolved ones too, kept up to date. Null until they're loaded. */
export function useThreads(page: number) {
  const [threads, setThreads] = useState<Thread[] | null>(null)
  // Numbered, so a slow, older answer can't overwrite a newer one.
  const loads = useRef(0)

  const load = useCallback(async () => {
    const now = ++loads.current
    try {
      const loaded = await api.threads(page)
      if (now === loads.current) setThreads(loaded)
    } catch {
      // The page says itself what's wrong with it. The stream loads them again once it's back.
    }
  }, [page])

  useEffect(() => {
    const watcher = (changed: number | null) => {
      if (changed === null || changed === page) void load()
    }
    watchers.add(watcher)
    void load()
    return () => {
      watchers.delete(watcher)
    }
  }, [page, load])

  /** Shows a thread as a change left it, before everyone is told of it. */
  const put = useCallback((thread: Thread) => {
    loads.current++
    setThreads((before) => {
      const list = before ?? []
      return list.some(({ id }) => id === thread.id) ? list.map((old) => (old.id === thread.id ? thread : old)) : [...list, thread]
    })
  }, [])

  return { threads, load, put }
}

/** What's typed and not sent yet, by what it's for: it's there again when that's shown again. */
export const written = new Map<string, string>()

/** When a comment was written: the time today, "Yesterday", else the day. */
export function commentDate(date: string, short: (date: string, now?: Date) => string, now = new Date()): string {
  const text = short(date, now)
  return new Date(date).toDateString() === now.toDateString() ? `Today, ${text}` : text
}
