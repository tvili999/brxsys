import { Avatar, Card, CardHeader, List, ListItem } from '@brxsys/ui-kit'
import type { Account } from './account'
import { ConnectAccount } from './ConnectAccount'
import { ConnectedAccount } from './ConnectedAccount'
import { DisconnectModal } from './DisconnectModal'
import type { AccountConnectionViewModel } from './useAccountConnection'

type Props = {
  account: Account
  connection: AccountConnectionViewModel
  returnAddress: string
}

export function AccountView({ account, connection, returnAddress }: Props) {
  const { username, provider } = account
  return (
    <>
      <Card>
        <CardHeader title="Account" />
        <List>
          <ListItem
            leading={<Avatar name={username} shape="circle" size={36} tone="accent" />}
            title={username}
            description="Signed in"
          />
        </List>
      </Card>
      {provider ? (
        <Card>
          <CardHeader
            title={provider.name}
            description={`Sign in to brxsys with your account at ${provider.name}.`}
          />
          {account.connection ? (
            <ConnectedAccount
              connection={account.connection}
              providerName={provider.name}
              onDisconnect={connection.askToDisconnect}
            />
          ) : (
            <ConnectAccount
              connection={connection}
              providerName={provider.name}
              returnAddress={returnAddress}
            />
          )}
          <DisconnectModal connection={connection} providerName={provider.name} />
        </Card>
      ) : (
        <Card>
          <CardHeader
            title="Identity provider"
            description="None is set up. It's set on the server, and you can then connect your account here."
          />
        </Card>
      )}
    </>
  )
}
