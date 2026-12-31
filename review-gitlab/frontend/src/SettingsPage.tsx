import { Banner, Button, Card, CardHeader, EmptyState } from '@brxsys/ui-kit'
import { Plus, RefreshCw, Server as ServerIcon } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { ServerCard } from './ServerCard'
import { ServerForm } from './ServerForm'
import { useServers } from './useServers'

/** The package's page in the system's settings: the servers, and the user's accounts at them. */
export function SettingsPage() {
  const { servers, error, load } = useServers()
  const [adding, setAdding] = useState(false)
  /** Whether the form was closed: the button for it is back, and gets the focus. */
  const [closed, setClosed] = useState(false)
  const close = () => {
    setAdding(false)
    setClosed(true)
  }

  return (
    <main className="settings">
      <div className="settings-top">
        <p>Everyone in this brxsys shares the servers. Your account at each is only yours: others see just how many are connected.</p>
        {!adding && servers && servers.length > 0 && (
          <Button size="sm" variant="soft" icon={<Plus />} autoFocus={closed} onClick={() => setAdding(true)}>
            Add a server
          </Button>
        )}
      </div>
      {error && (
        <Banner
          title="The servers can’t be shown"
          actions={
            <Button size="sm" icon={<RefreshCw />} onClick={() => void load()}>
              Try again
            </Button>
          }
        >
          {error}
        </Banner>
      )}
      {!servers && !error && <span className="bx-spinner" role="status" aria-label="Loading" />}
      {adding && (
        <Card>
          <CardHeader title="Add a GitLab server" />
          <ServerForm
            onCancel={close}
            onSaved={() => {
              close()
              void load()
            }}
          />
        </Card>
      )}
      {servers?.map((server) => <ServerCard key={server.id} server={server} reload={load} />)}
      {servers?.length === 0 && !adding && (
        <EmptyState
          icon={<ServerIcon />}
          title="No GitLab server yet"
          description="Add yours to see its merge requests in tasks."
          action={
            <Button variant="primary" size="sm" icon={<Plus />} autoFocus={closed} onClick={() => setAdding(true)}>
              Add a server
            </Button>
          }
        />
      )}
    </main>
  )
}
