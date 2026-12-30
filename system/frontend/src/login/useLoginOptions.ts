import { useEffect, useState } from 'react'
import { fetchLoginOptions, type LoginOptions } from './loginOptions'

const RETRY_MS = 2000

export function useLoginOptions(): LoginOptions | null {
  const [options, setOptions] = useState<LoginOptions | null>(null)

  useEffect(() => {
    let left = false
    let retry: number | undefined
    const load = async () => {
      try {
        const loaded = await fetchLoginOptions()
        if (!left) setOptions(loaded)
      } catch {
        if (!left) retry = window.setTimeout(load, RETRY_MS)
      }
    }
    void load()
    return () => {
      left = true
      window.clearTimeout(retry)
    }
  }, [])

  return options
}
