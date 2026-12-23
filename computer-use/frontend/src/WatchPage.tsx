import { Banner, Button, EmptyState, IconButton, Nav, NavItem, Pill, Select, formatTimeAgo } from '@brxsys/ui-kit'
import {
  ArrowLeft,
  Bot,
  ExternalLink,
  MessageSquare,
  Monitor,
  MonitorOff,
  Plus,
  Power,
  TriangleAlert,
} from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState } from 'react'
import { errorMessage } from './api'
import { Frame } from './Frame'
import { PHONE_MEDIA, useMedia } from './media'
import { navigate } from './router'
import {
  environmentPage,
  loadDesktops,
  loadSessions,
  startSession,
  type Environment,
  type Session,
  type Setup,
} from './setup'
import { Split } from './Split'
import { statusOf } from './status'
import { usePolling } from './usePolling'

const ENVIRONMENT_REFRESH_MS = 5000
const SESSIONS_REFRESH_MS = 10_000

type Tab = 'desktop' | 'chat'

/**
 * An environment's watch page (`/env/<name>[?session=<id>]`): its screen on the left, an agent
 * session's chat on the right, with a divider between them. On a phone they're two tabs instead;
 * both stay mounted, so the screen and the chat stay connected while the other one shows, and when
 * the page crosses between the two layouts.
 *
 * The session is the one in the URL, else the environment's newest. A new one is started by the
 * backend, which tells it which environment it works on.
 */
export function WatchPage({ setup, core, name, query }: { setup: Setup; core: string; name: string; query: string }) {
  const phone = useMedia(PHONE_MEDIA)
  const [tab, setTab] = useState<Tab>('desktop')
  const loadEnvironments = useCallback(() => loadDesktops(core), [core])
  const environments = usePolling(loadEnvironments, ENVIRONMENT_REFRESH_MS)
  const snapshot = environments.data
  const environment = snapshot?.desktops.find((desktop) => desktop.name === name) ?? null

  const asked = Number(new URLSearchParams(query).get('session'))
  const chosen = Number.isInteger(asked) && asked > 0 ? asked : null

  const desktop = (
    <DesktopPane
      name={name}
      core={core}
      environment={environment}
      loaded={snapshot !== null}
      error={snapshot === null ? environments.error : null}
    />
  )
  const chat = setup.agent ? (
    <ChatPane
      agent={setup.agent}
      name={name}
      chosen={chosen}
      // Sessions start only on an environment with a desktop (the backend checks too). Until the
      // environments are known, the button is there.
      canStart={snapshot === null || environment !== null}
    />
  ) : (
    <div className="pane-state">
      <EmptyState
        icon={<Bot />}
        title="The agent isn't installed"
        description="The chat here is an agent session. Install the agent package to start one."
      />
    </div>
  )

  return (
    <div className="watch">
      <header className="watch-bar">
        <IconButton variant="ghost" size="sm" label="All environments" icon={<ArrowLeft />} onClick={() => navigate('/')} />
        <h1 className="watch-name">{name}</h1>
        {environment && <EnvironmentStatus environment={environment} />}
        <a
          className="watch-link"
          href={environmentPage(core, name)}
          target="_top"
          aria-label="Open in Environments"
          title="Open in Environments"
        >
          <ExternalLink aria-hidden />
          <span className="watch-link-text">Open in Environments</span>
        </a>
      </header>
      {phone && (
        <Nav aria-label="Show" className="watch-tabs">
          <NavItem icon={<Monitor />} active={tab === 'desktop'} onClick={() => setTab('desktop')}>
            Desktop
          </NavItem>
          <NavItem icon={<MessageSquare />} active={tab === 'chat'} onClick={() => setTab('chat')}>
            Chat
          </NavItem>
        </Nav>
      )}
      {/* One tree for both layouts: crossing the breakpoint keeps the screen and the chat. */}
      <Split
        label="Resize the desktop and the chat"
        stacked={phone ? (tab === 'desktop' ? 'left' : 'right') : undefined}
        left={
          <section className="pane" aria-label="Desktop">
            {desktop}
          </section>
        }
        right={
          <section className="pane" aria-label="Chat">
            {chat}
          </section>
        }
      />
    </div>
  )
}

function EnvironmentStatus({ environment }: { environment: Environment }) {
  const { label, tone } = statusOf(environment)
  return (
    <Pill tone={tone} dot>
      {label}
    </Pill>
  )
}

/** The environment's screen; why there's none yet over it, when it isn't running. The screen stays
 * mounted meanwhile: it connects by itself once the environment runs. */
function DesktopPane({
  name,
  core,
  environment,
  loaded,
  error,
}: {
  name: string
  core: string
  environment: Environment | null
  loaded: boolean
  error: string | null
}) {
  if (!loaded) {
    return (
      <div className="pane-state">
        {error ? (
          <EmptyState icon={<TriangleAlert />} title="Couldn't load the environments" description={error} />
        ) : (
          <span className="bx-spinner" aria-label="Loading" />
        )}
      </div>
    )
  }
  if (!environment) {
    return (
      <div className="pane-state">
        <EmptyState
          icon={<MonitorOff />}
          title={`There's no environment called ${name} with a desktop`}
          description="Only VMs, and containers made from a desktop image, have one."
          action={<OpenEnvironments href={environmentPage(core)} label="Open Environments" />}
        />
      </div>
    )
  }
  const cover = coverOf(environment)
  return (
    <div className="desktop">
      <Frame pkg={environment.provider} path={environment.screen_url!} title={`${name}'s screen`} />
      {cover && (
        <div className="pane-state pane-cover">
          <EmptyState
            icon={cover.busy ? <span className="bx-spinner" aria-hidden /> : <Power />}
            title={cover.title}
            description={cover.description}
            action={
              cover.busy ? undefined : <OpenEnvironments href={environmentPage(core, name)} label={`Open ${name}`} />
            }
          />
        </div>
      )}
    </div>
  )
}

/** What covers the screen, if anything: an environment that isn't running says why. */
function coverOf(environment: Environment): { title: string; description?: string; busy: boolean } | null {
  const { name, status, reason } = environment
  switch (status) {
    case 'running':
      return null
    case 'stopped':
      return { title: `${name} is stopped`, description: 'Start it on its page; its screen shows here once it runs.', busy: false }
    case 'creating':
    case 'starting':
      return { title: `${name} is starting`, description: 'Its screen shows here once it runs.', busy: true }
    case 'stopping':
      return { title: `${name} is stopping`, busy: true }
    default:
      return { title: `${name} isn't available`, description: reason, busy: false }
  }
}

function OpenEnvironments({ href, label }: { href: string; label: string }) {
  return (
    <a className="bx-button bx-button--sm" href={href} target="_top">
      <ExternalLink aria-hidden />
      {label}
    </a>
  )
}

/** The chat of the session chosen, with the environment's other sessions to switch to and a button
 * for a new one (with `canStart`: not for an environment that isn't there, or has no desktop). */
function ChatPane({
  agent,
  name,
  chosen,
  canStart,
}: {
  agent: string
  name: string
  chosen: number | null
  canStart: boolean
}) {
  const load = useCallback(() => loadSessions(name), [name])
  const { data: listed, setData, error } = usePolling(load, SESSIONS_REFRESH_MS)
  const [starting, setStarting] = useState(false)
  // Set at once, so a second click before the button shows it's busy starts no second session.
  const startingNow = useRef(false)
  const [startError, setStartError] = useState<string | null>(null)

  const sessions = listed ?? []
  const session = sessions.find((s) => s.id === chosen) ?? (chosen === null ? sessions[0] : undefined)

  // A session in the URL that isn't the environment's (deleted, or someone else's): the newest.
  useEffect(() => {
    if (listed && chosen !== null && !listed.some((s) => s.id === chosen)) {
      navigate(`/env/${encodeURIComponent(name)}`, { replace: true })
    }
  }, [listed, chosen, name])

  const choose = (id: number) => navigate(`/env/${encodeURIComponent(name)}?session=${id}`, { replace: true })
  const start = async () => {
    if (startingNow.current) return
    startingNow.current = true
    setStarting(true)
    setStartError(null)
    try {
      const started = await startSession(name)
      setData((current) => [started, ...(current ?? []).filter((s) => s.id !== started.id)])
      choose(started.id)
    } catch (err) {
      setStartError(errorMessage(err))
    } finally {
      startingNow.current = false
      setStarting(false)
    }
  }

  let body
  if (listed === null) {
    body = (
      <div className="pane-state">
        {error ? (
          <EmptyState icon={<TriangleAlert />} title="Couldn't load the sessions" description={error} />
        ) : (
          <span className="bx-spinner" aria-label="Loading" />
        )}
      </div>
    )
  } else if (!session) {
    body = (
      <div className="pane-state">
        {canStart ? (
          <EmptyState
            icon={<MessageSquare />}
            title={`No session on ${name} yet`}
            description="Start one, then tell the agent what to do: you see it work on the desktop."
            action={
              <Button variant="primary" size="sm" icon={<Plus />} loading={starting} onClick={() => void start()}>
                Start a session
              </Button>
            }
          />
        ) : (
          <EmptyState
            icon={<MessageSquare />}
            title={`No session on ${name}`}
            description="Sessions start on an environment with a desktop."
          />
        )}
      </div>
    )
  } else {
    body = <Frame pkg={agent} path={`/embed#${session.id}`} title="The agent's chat" />
  }

  return (
    <div className="chat">
      {listed !== null && sessions.length > 0 && (
        <div className="chat-bar">
          <Select
            aria-label="Session"
            shellClassName="chat-sessions"
            value={session?.id ?? ''}
            onChange={(event) => choose(Number(event.target.value))}
          >
            {sessions.map((s) => (
              <option key={s.id} value={s.id}>
                {sessionLabel(s)}
              </option>
            ))}
          </Select>
          {canStart && (
            <Button size="sm" icon={<Plus />} loading={starting} onClick={() => void start()}>
              New session
            </Button>
          )}
        </div>
      )}
      {startError && (
        <Banner title="Couldn't start a session" className="chat-banner">
          {startError}
        </Banner>
      )}
      {listed !== null && error && (
        <Banner tone="peach" title="Couldn't refresh the sessions" className="chat-banner">
          {error}
        </Banner>
      )}
      <div className="chat-body">{body}</div>
    </div>
  )
}

function sessionLabel(session: Session) {
  const state = session.waiting ? ' · waiting for you' : session.running ? ' · working' : ''
  return `Session ${session.id} · started ${formatTimeAgo(session.created_at)}${state}`
}
