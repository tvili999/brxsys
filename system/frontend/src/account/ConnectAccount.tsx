import { Banner, Button, CopyField, Field, Stack } from '@brxsys/ui-kit'
import { providerFailureText } from '../login/providerFailure'
import type { AccountConnectionViewModel } from './useAccountConnection'

type Props = {
  connection: AccountConnectionViewModel
  providerName: string
  returnAddress: string
}

export function ConnectAccount({ connection, providerName, returnAddress }: Props) {
  const { connecting, connectFailure, connect } = connection
  const failure =
    connectFailure && providerFailureText(connectFailure, { providerName, passwordInstead: false })
  return (
    <Stack gap={4}>
      <Field
        label="Return address"
        hint={`Copy it into this system's application in ${providerName}. Without it, ${providerName} refuses to connect.`}
      >
        <CopyField value={returnAddress} copyLabel="Copy the return address" />
      </Field>
      {failure && <Banner title={failure.title}>{failure.nextStep}</Banner>}
      <div>
        <Button
          variant="primary"
          className="account-connect"
          loading={connecting}
          onClick={() => void connect()}
        >
          {connecting ? `Opening ${providerName}…` : `Connect ${providerName}`}
        </Button>
      </div>
    </Stack>
  )
}
