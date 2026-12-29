import { Button } from '@brxsys/ui-kit'
import { ArrowDownToLine } from '@brxsys/ui-kit/icons'
import { ChangesView } from './ChangesView'
import { ConnectFrame } from './ConnectFrame'
import { Loading, ProblemNotice } from './Notice'
import { system } from './session'
import { useReview } from './useReview'

/** The merge request at an address, or why it isn't shown. */
export function Viewer({ address, inTask = false }: { address: string; inTask?: boolean }) {
  const { shown, outdated, updating, retry, update } = useReview(system, address)
  switch (shown.state) {
    case 'loading':
      return <Loading />
    case 'failed':
      return <ProblemNotice problem={shown.problem} address={address} inTask={inTask} onRetry={retry} />
    case 'connect':
      return <ConnectFrame pkg={shown.provider.pkg} name={shown.provider.name} page={shown.page} onConnected={retry} />
    case 'ready':
      return (
        <ChangesView
          review={shown.review}
          files={shown.files}
          providerName={shown.provider.name || shown.provider.pkg}
          titled={!inTask}
          news={
            outdated && (
              <Button size="sm" variant="soft" icon={<ArrowDownToLine />} loading={updating} onClick={update}>
                Show the new changes
              </Button>
            )
          }
        />
      )
  }
}
