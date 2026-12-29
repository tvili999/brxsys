import { useCallback, useEffect, useState } from 'react'
import { api, type RunPipeline } from '../api'

/** A run's pipeline never changes, so each is asked for once. */
const loaded = new Map<number, RunPipeline>()

/** The pipeline of a run: null while it loads, with the error if it can't. */
export function useRunPipeline(run: number | null) {
  const [, setCount] = useState(0)
  const [failed, setFailed] = useState<{ run: number; error: string } | null>(null)
  const load = useCallback(() => {
    if (run === null || loaded.has(run)) return
    setFailed(null)
    api.run(run).then(
      ({ pipeline }) => {
        loaded.set(run, pipeline)
        setCount((count) => count + 1)
      },
      (err) => setFailed({ run, error: err instanceof Error ? err.message : String(err) }),
    )
  }, [run])
  useEffect(load, [load])
  return {
    pipeline: (run !== null && loaded.get(run)) || null,
    error: failed !== null && failed.run === run ? failed.error : null,
    retry: load,
  }
}
