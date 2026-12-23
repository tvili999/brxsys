import { Banner, Button, Card, EmptyState } from '@brxsys/ui-kit'
import { MapPinOff, PackageX, RefreshCw, TriangleAlert } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState } from 'react'
import { errorMessage } from './api'
import { EnvironmentsPage } from './EnvironmentsPage'
import { navigate, useRoute } from './router'
import { loadSetup, type Setup } from './setup'
import { WatchPage } from './WatchPage'

/**
 * - `/`: the environments with a desktop;
 * - `/env/<name>[?session=<id>]`: an environment's watch page.
 *
 * Both need the environments' core package; the agent only for the chat.
 */
export default function App() {
  const route = useRoute()
  const [path, query = ''] = route.split('?', 2)
  const [setup, setSetup] = useState<Setup | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [attempt, setAttempt] = useState(0)
  const retry = useCallback(() => {
    setError(null)
    setAttempt((n) => n + 1)
  }, [])

  useEffect(() => {
    let cancelled = false
    loadSetup().then(
      (loaded) => !cancelled && setSetup(loaded),
      (err) => !cancelled && setError(errorMessage(err)),
    )
    return () => {
      cancelled = true
    }
  }, [attempt])

  if (!setup) {
    return (
      <div className="page">
        {error ? (
          <EmptyState
            icon={<TriangleAlert />}
            title="Couldn't load computer use"
            description={error}
            action={
              <Button size="sm" icon={<RefreshCw />} onClick={retry}>
                Retry
              </Button>
            }
          />
        ) : (
          <div className="loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
      </div>
    )
  }
  if (!setup.environment) {
    return (
      <div className="page">
        <Card>
          {setup.error && <Banner title="Couldn't look up the packages">{setup.error}</Banner>}
          <EmptyState
            icon={<PackageX />}
            title="The environment package isn't installed"
            description="Computer use shows the desktops of environments. Install the environment package, and a provider with desktops such as environment-incus."
            action={
              <Button size="sm" icon={<RefreshCw />} onClick={retry}>
                Check again
              </Button>
            }
          />
        </Card>
      </div>
    )
  }

  if (path === '/' || path === '') return <EnvironmentsPage setup={setup} core={setup.environment} />
  const watched = /^\/env\/([a-z][a-z0-9-]*)\/?$/.exec(path)
  if (watched) {
    // Keyed, so another environment starts fresh.
    return <WatchPage key={watched[1]} setup={setup} core={setup.environment} name={watched[1]} query={query} />
  }
  return (
    <div className="page">
      <EmptyState
        className="not-found"
        icon={<MapPinOff />}
        title="Nothing here"
        description="Environment names are lowercase letters, digits and dashes."
        action={
          <Button size="sm" onClick={() => navigate('/')}>
            All environments
          </Button>
        }
      />
    </div>
  )
}
