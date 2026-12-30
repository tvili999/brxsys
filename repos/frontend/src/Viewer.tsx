import type { ReactNode } from 'react'
import { ChangesView } from './ChangesView'
import { ConnectFrame } from './ConnectFrame'
import { Loading, ProblemNotice } from './Notice'
import { system } from './session'
import { useReview } from './useReview'

type ViewerProps = {
  address: string
  commit: string | null
  onCommit: (commit: string | null) => void
  fix: string
  titled: boolean
  beside?: ReactNode
}

/** The merge request at an address, or why it isn't shown. */
export function Viewer({ address, commit, onCommit, ...frame }: ViewerProps) {
  return <OpenedReview opened={useReview(system, address)} address={address} commit={commit} onCommit={onCommit} {...frame} />
}

export function OpenedReview({ opened, address, commit, onCommit, fix, titled, beside }: ViewerProps & { opened: ReturnType<typeof useReview> }) {
  const { shown, outdated, updating, retry, connect, update, lookAgain } = opened
  switch (shown.state) {
    case 'loading':
      return <Loading />
    case 'failed':
      return <ProblemNotice problem={shown.problem} address={address} fix={fix} onRetry={retry} />
    case 'connect':
      return <ConnectFrame pkg={shown.provider.pkg} name={shown.provider.name} page={shown.page} onConnected={retry} />
    case 'ready':
      return (
        <ChangesView
          review={shown.review}
          files={shown.files}
          provider={shown.provider}
          address={address}
          commit={commit}
          onCommit={onCommit}
          onConnect={connect}
          titled={titled}
          beside={beside}
          lookAgain={lookAgain}
          showNewer={update}
          news={outdated ? { coming: updating, show: update } : null}
        />
      )
  }
}
