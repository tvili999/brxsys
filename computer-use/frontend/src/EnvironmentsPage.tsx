import { Banner, Card, CardHeader, EmptyState, Pill } from '@brxsys/ui-kit'
import { ExternalLink, Monitor, MonitorOff } from '@brxsys/ui-kit/icons'
import { useCallback } from 'react'
import { navigate } from './router'
import { environmentPage, loadDesktops, type Environment, type Setup } from './setup'
import { statusOf } from './status'
import { usePolling } from './usePolling'

const REFRESH_MS = 5000

/** The page (`/`): the environments with a desktop, each opening its watch page. */
export function EnvironmentsPage({ setup, core }: { setup: Setup; core: string }) {
  const load = useCallback(() => loadDesktops(core), [core])
  const { data, error } = usePolling(load, REFRESH_MS)
  const desktops = data?.desktops ?? []

  return (
    <div className="page">
      <Card>
        <CardHeader
          title="Computer use"
          description="Watch the agent work on an environment's desktop, and tell it what to do."
        />
        {setup.error && <Banner title="Couldn't look up the packages">{setup.error}</Banner>}
        {!setup.agent && (
          <Banner tone="peach" title="The agent isn't installed">
            The desktops show, but there's no agent to work on them. Install the agent package to chat with one.
          </Banner>
        )}
        {error && <Banner title="Couldn't load the environments">{error}</Banner>}
        {data?.error && <Banner title="Couldn't find the environment providers">{data.error}</Banner>}
        {data === null && !error && (
          <div className="loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {data && desktops.length === 0 && (
          <EmptyState
            icon={<MonitorOff />}
            title="No environment has a desktop"
            description="Make one on the Environments page: New environment, then a container from a desktop image (such as Debian 13 desktop) or a VM."
            action={
              <a className="bx-button bx-button--primary bx-button--sm" href={environmentPage(core)} target="_top">
                <ExternalLink aria-hidden />
                Open Environments
              </a>
            }
          />
        )}
        {desktops.length > 0 && (
          <ul className="desktops" aria-label="Environments with a desktop">
            {desktops.map((environment) => (
              <li key={`${environment.provider}/${environment.name}`}>
                <DesktopCard environment={environment} />
              </li>
            ))}
          </ul>
        )}
      </Card>
    </div>
  )
}

function DesktopCard({ environment }: { environment: Environment }) {
  const { label, tone } = statusOf(environment)
  const about = [environment.provider_name, ...(environment.details ?? [])].join(' · ')
  return (
    <button
      type="button"
      className="desktop-card"
      onClick={() => navigate(`/env/${encodeURIComponent(environment.name)}`)}
    >
      <Monitor className="desktop-card-icon" aria-hidden />
      <span className="desktop-card-text">
        <span className="desktop-card-name">{environment.name}</span>
        <span className="desktop-card-about">{about}</span>
      </span>
      <Pill tone={tone} dot>
        {label}
      </Pill>
    </button>
  )
}
