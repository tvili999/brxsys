import { Banner, Button, Card, CardHeader, IconButton, Modal } from '@brxsys/ui-kit'
import { Pencil, Trash2 } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { expiry } from './accounts'
import { api, type Server } from './api'
import { ConnectForm } from './ConnectForm'
import { ServerForm } from './ServerForm'
import { useAction } from './useAction'

/** A server with the user's account at it. `reload` reads the servers again. */
export function ServerCard({ server, reload }: { server: Server; reload: () => Promise<void> }) {
  const [open, setOpen] = useState<'edit' | 'connect' | 'remove' | null>(null)
  /** What was closed last: its button is back, and gets the focus. */
  const [closed, setClosed] = useState<typeof open>(null)
  const removal = useAction()
  const disconnection = useAction()
  const { account } = server
  const close = () => {
    setClosed(open)
    setOpen(null)
  }
  const others = server.accounts - (account ? 1 : 0)

  if (open === 'edit') {
    return (
      <Card>
        <CardHeader title={`Change ${server.name}`} />
        <ServerForm
          server={server}
          onCancel={close}
          onSaved={() => {
            close()
            void reload()
          }}
        />
      </Card>
    )
  }

  const remove = () =>
    removal.run(async () => {
      await api.remove(server.id)
      close()
      await reload()
    })

  const disconnect = () =>
    disconnection.run(async () => {
      await api.disconnect(server.id)
      await reload()
    })

  return (
    <Card role="group" aria-label={server.name}>
      <CardHeader
        title={server.name}
        description={<span className="address">{server.address}</span>}
        actions={
          <div className="card-actions">
            <IconButton
              size="sm"
              autoFocus={closed === 'edit'}
              label={`Change ${server.name}`}
              icon={<Pencil />}
              onClick={() => setOpen('edit')}
            />
            <IconButton size="sm" label={`Remove ${server.name}`} icon={<Trash2 />} onClick={() => setOpen('remove')} />
          </div>
        }
      />
      <div className="account">
        <div className="account-text">
          {account ? (
            <>
              <strong>
                {account.name} (@{account.username})
              </strong>
              <Expiry day={account.expires_at} />
            </>
          ) : (
            <span className="account-note">You have no account connected here.</span>
          )}
        </div>
        {open !== 'connect' && (
          <div className="card-actions">
            <Button size="sm" variant={account ? 'default' : 'soft'} autoFocus={closed === 'connect'} onClick={() => setOpen('connect')}>
              {account ? 'Replace the token' : 'Connect'}
            </Button>
            {account && (
              <Button size="sm" variant="soft-danger" loading={disconnection.busy} disabled={disconnection.busy} onClick={() => void disconnect()}>
                Disconnect
              </Button>
            )}
          </div>
        )}
      </div>
      {disconnection.error && <Banner title="Your account wasn’t disconnected">{disconnection.error}</Banner>}
      {open === 'connect' && (
        <ConnectForm
          server={server}
          onCancel={close}
          onMoved={() => void reload()}
          onConnected={() => {
            close()
            void reload()
          }}
        />
      )}
      <Modal
        open={open === 'remove'}
        onClose={close}
        tone="rose"
        icon={<Trash2 />}
        title={`Remove ${server.name}?`}
        description={removalWarning(others, account !== null)}
        actions={
          <>
            <Button onClick={close} disabled={removal.busy}>
              Cancel
            </Button>
            <Button variant="danger" loading={removal.busy} disabled={removal.busy} onClick={() => void remove()}>
              Remove
            </Button>
          </>
        }
      >
        {removal.error && <Banner title="The server wasn’t removed">{removal.error}</Banner>}
      </Modal>
    </Card>
  )
}

function removalWarning(others: number, own: boolean): string {
  const start = 'Nobody can open its merge requests here any more.'
  if (others === 0) return own ? `${start} Your account is disconnected.` : start
  const people = others === 1 ? '1 other user’s account' : `${others} other users’ accounts`
  return `${start} ${own ? `Your account and ${people} are` : `${people} ${others === 1 ? 'is' : 'are'}`} disconnected.`
}

function Expiry({ day }: { day: string | null }) {
  const { text, soon } = expiry(day)
  return <span className={soon ? 'account-note account-note--soon' : 'account-note'}>{text}.</span>
}
