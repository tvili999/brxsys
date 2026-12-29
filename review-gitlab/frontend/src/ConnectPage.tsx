import { Button, Card, EmptyState } from '@brxsys/ui-kit'
import { KeyRound, RefreshCw, TriangleAlert } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { readQuery, shortAddress } from './accounts'
import { onConnectedElsewhere } from './connected'
import { ConnectForm } from './ConnectForm'
import { useServers } from './useServers'

/** Tells the viewer around this page to go on (see merge-requests/provider-api). */
const goOn = () => window.parent.postMessage({ type: 'brxsys-review:connected' }, window.location.origin)

/** What the viewer shows in its own place while the user has no account at the server. */
export function ConnectPage() {
  const [{ server: id, why }] = useState(() => readQuery(window.location.search))
  const { servers, error, load } = useServers()
  const [connected, setConnected] = useState(false)
  const server = servers?.find((server) => server.id === id)

  const finish = () => {
    setConnected(true)
    goOn()
  }
  useEffect(() => onConnectedElsewhere(id, finish), [id])

  return <main className="connect-page">{content()}</main>

  function content() {
    if (!servers && !error) return <span className="bx-spinner" role="status" aria-label="Loading" />
    if (!server) {
      const gone = 'This GitLab server isn’t set up any more. See the GitLab package’s settings.'
      return (
        <EmptyState
          role="alert"
          icon={<TriangleAlert />}
          title="You can’t connect now"
          description={error ?? gone}
          action={
            <Button size="sm" icon={<RefreshCw />} onClick={() => void load()}>
              Try again
            </Button>
          }
        />
      )
    }
    return (
      <Card className="connect-card">
        <span className="connect-icon">
          <KeyRound aria-hidden />
        </span>
        <h1>Connect {shortAddress(server.address)}</h1>
        {why && (
          <p className="connect-why" role="status">
            {why} Connect with a new one.
          </p>
        )}
        <p className="connect-about">
          The merge request is there. It’s read with your token, and your comments are posted as you. You do this once.
        </p>
        {connected ? (
          <p role="status">Your account is connected.</p>
        ) : (
          <ConnectForm
            server={server}
            onConnected={finish}
            onMoved={() => void load()}
          />
        )}
      </Card>
    )
  }
}
