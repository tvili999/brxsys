import { useCallback, useEffect, useState } from 'react'
import { api, messageOf, type Server } from './api'

/** The servers with the user's accounts. Null until they've come. */
export function useServers() {
  const [servers, setServers] = useState<Server[] | null>(null)
  const [error, setError] = useState<string | null>(null)

  const load = useCallback(
    () =>
      api.servers().then(
        (servers) => {
          setServers(servers)
          setError(null)
        },
        (err: unknown) => setError(messageOf(err)),
      ),
    [],
  )
  useEffect(() => void load(), [load])

  return { servers, error, load }
}
