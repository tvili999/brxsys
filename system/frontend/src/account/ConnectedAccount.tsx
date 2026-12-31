import { Button, IconCircle, List, ListItem, formatTimeAgo } from '@brxsys/ui-kit'
import { Link } from '@brxsys/ui-kit/icons'
import { disconnectLockText, type Connection } from './account'

type Props = { connection: Connection; providerName: string; onDisconnect: () => void }

export function ConnectedAccount({ connection, providerName, onDisconnect }: Props) {
  const { accountName, connectedAt, disconnectLock } = connection
  return (
    <>
      <List>
        <ListItem
          leading={
            <IconCircle tone="green" size={36}>
              <Link />
            </IconCircle>
          }
          title={accountName}
          description={`Connected ${formatTimeAgo(connectedAt)}`}
          actions={
            <Button
              size="sm"
              variant="soft-danger"
              disabled={disconnectLock !== null}
              onClick={onDisconnect}
            >
              Disconnect…
            </Button>
          }
        />
      </List>
      {disconnectLock && (
        <p className="bx-small bx-muted">{disconnectLockText(disconnectLock, providerName)}</p>
      )}
    </>
  )
}
