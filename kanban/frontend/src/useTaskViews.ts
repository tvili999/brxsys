import { useEffect, useState } from 'react'
import { api, type PackageView } from './api'

/** How long a link to a view waits for the list before the task shows without it. */
const WAIT_MS = 2_000

export type TaskViews = {
  /** Null while they aren't known. */
  views: PackageView[] | null
  /** They may be known in a moment. */
  waiting: boolean
}

/** The tabs other packages add to tasks. `version` is bumped when they may have changed. */
export function useTaskViews(version: number, anonymous: boolean): TaskViews {
  const [views, setViews] = useState<PackageView[] | null>(null)
  const [late, setLate] = useState(false)
  useEffect(() => {
    const timer = setTimeout(() => setLate(true), WAIT_MS)
    return () => clearTimeout(timer)
  }, [])
  useEffect(() => {
    if (anonymous) return
    let live = true
    api.taskViews().then(
      // A kanban that has just started doesn't know them yet, and tells when it does. Until then
      // the open ones stay.
      (loaded) => live && loaded && setViews(loaded),
      // Asked again once the stream is back.
      () => {},
    )
    return () => {
      live = false
    }
  }, [version, anonymous])
  return { views, waiting: views === null && !late }
}
