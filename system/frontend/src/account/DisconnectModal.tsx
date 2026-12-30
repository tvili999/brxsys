import { Banner, Button, Modal } from '@brxsys/ui-kit'
import { Unlink } from '@brxsys/ui-kit/icons'
import type { AccountConnectionViewModel } from './useAccountConnection'

type Props = { connection: AccountConnectionViewModel; providerName: string }

export function DisconnectModal({ connection, providerName }: Props) {
  const { asking, disconnecting, disconnectError, keepConnected, confirmDisconnect } = connection
  return (
    <Modal
      open={asking}
      onClose={keepConnected}
      icon={<Unlink />}
      tone="rose"
      title={`Disconnect ${providerName}?`}
      description="You can then only sign in with your password. You can connect it again later."
      actions={
        <>
          <Button onClick={keepConnected} disabled={disconnecting}>
            Cancel
          </Button>
          <Button variant="danger" loading={disconnecting} onClick={() => void confirmDisconnect()}>
            Disconnect
          </Button>
        </>
      }
    >
      {disconnectError && <Banner title="Couldn't disconnect">{disconnectError}</Banner>}
    </Modal>
  )
}
