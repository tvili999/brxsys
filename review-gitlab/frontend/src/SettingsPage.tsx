import { Banner, Button, EmptyState } from '@brxsys/ui-kit'
import { RefreshCw, Server as ServerIcon } from '@brxsys/ui-kit/icons'
import { useServers } from './useServers'

/** The package's page in the system's settings: the servers, and the user's accounts at them. */
export function SettingsPage() {
  const { servers, error, load } = useServers()

  return (
    <main className="settings">
      <div className="settings-top">
        <p>Everyone in this brxsys shares the servers. Your account at each is only yours: others see just how many are connected.</p>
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
      {servers?.map((server) => (
        <p key={server.id}>
          {server.name}: <span className="address">{server.address}</span>
        </p>
      ))}
      {servers?.length === 0 && (
        <EmptyState
          icon={<ServerIcon />}
          title="No GitLab server yet"
          description="Add yours to see its merge requests in tasks."
        />
      )}
    </main>
  )
}
