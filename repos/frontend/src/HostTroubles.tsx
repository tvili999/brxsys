import { Banner, Button } from '@brxsys/ui-kit'
import { KeyRound } from '@brxsys/ui-kit/icons'
import type { Connecting } from './AddProjects'
import type { HomeState } from './home'
import { hostName, hostOf, type Host } from './hosts'

type HostTroublesProps = {
  state: HomeState
  hosts: Host[]
  onRetry: (host: string) => void
  onLookAgain: () => void
  onConnect: (host: Connecting) => void
}

export function HostTroubles({ state, hosts, onRetry, onLookAgain, onConnect }: HostTroublesProps) {
  const { favorites, hostTroubles, providers, silent } = state
  const used = new Set(favorites?.map(({ address }) => hostOf(address, providers)?.address))
  const isMissed = silent.length > 0 && used.has(undefined)
  return (
    <>
      {hosts.map((host) => {
        const trouble = used.has(host.address) ? hostTroubles.get(host.address) : undefined
        const name = hostName(host.address)
        if (!trouble) return null
        if (trouble.kind === 'connect') {
          return (
            <Banner
              key={host.address}
              tone="peach"
              icon={<KeyRound />}
              title={`Connect your account at ${name}`}
              actions={
                <Button size="sm" onClick={() => onConnect({ host, page: trouble.page })}>
                  Connect
                </Button>
              }
            >
              Your projects there can’t be brought up to date without it.
            </Banner>
          )
        }
        return (
          <Banner
            key={host.address}
            title={`${name} can’t be reached`}
            actions={
              <Button size="sm" onClick={() => onRetry(host.address)}>
                Try again
              </Button>
            }
          >
            {trouble.said}
          </Banner>
        )
      })}
      {isMissed && (
        <Banner
          title={`${silent.join(', ')} ${silent.length === 1 ? 'doesn’t' : 'don’t'} answer`}
          actions={
            <Button size="sm" onClick={onLookAgain}>
              Try again
            </Button>
          }
        >
          Some of your projects can’t be brought up to date.
        </Banner>
      )}
    </>
  )
}
