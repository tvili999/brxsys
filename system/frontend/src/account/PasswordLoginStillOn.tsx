import { Banner } from '@brxsys/ui-kit'

type Props = { adminUsername: string; providerName: string }

export function PasswordLoginStillOn({ adminUsername, providerName }: Props) {
  return (
    <Banner tone="peach" title="Password login still works">
      It's set to off on the server. That takes effect as soon as the admin's account ({adminUsername}) is
      connected to {providerName}.
    </Banner>
  )
}
