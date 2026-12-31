import { Banner } from '@brxsys/ui-kit'
import { returnAddress } from '../../account/account'
import { AccountView } from '../../account/AccountView'
import { useAccount } from '../../account/useAccount'
import { useAccountConnection } from '../../account/useAccountConnection'
import { useReturnedFailure } from '../../login/useReturnedFailure'

export function AccountSection() {
  const { account, loadError, leaveForProvider, disconnect } = useAccount()
  const startFailure = useReturnedFailure()
  const connection = useAccountConnection({ leaveForProvider, disconnect, startFailure })

  if (loadError) return <Banner title="Couldn't load your account">{loadError}</Banner>
  if (!account) {
    return (
      <div className="settings-loading">
        <span className="bx-spinner" aria-label="Loading" />
      </div>
    )
  }
  return (
    <AccountView
      account={account}
      connection={connection}
      returnAddress={returnAddress(window.location.origin)}
    />
  )
}
