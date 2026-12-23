import {
  Banner,
  Button,
  Card,
  Container,
  DescriptionList,
  EmptyState,
  Modal,
  Nav,
  NavItem,
  formatTimeAgo,
} from '@brxsys/ui-kit'
import {
  Camera,
  Gauge,
  Info,
  Monitor,
  MonitorOff,
  Play,
  RotateCcw,
  Square,
  SquareTerminal,
  Trash2,
} from '@brxsys/ui-kit/icons'
import { useCallback, useState, type ReactNode } from 'react'
import { api, errorMessage } from '../api'
import { tellCore } from '../messages'
import { navigate } from '../router'
import { ResourcesModal } from './ResourcesModal'
import { Screen } from './Screen'
import { Snapshots } from './Snapshots'
import { Terminal } from './Terminal'
import { usePolling } from './usePolling'
import { kindOf, resourcesOf, type Vm } from './vm'

export type VmTab = 'overview' | 'terminal' | 'screen' | 'snapshots'

const TABS: { id: VmTab; label: string; Icon: typeof Info }[] = [
  { id: 'overview', label: 'Overview', Icon: Info },
  { id: 'terminal', label: 'Terminal', Icon: SquareTerminal },
  { id: 'screen', label: 'Screen', Icon: Monitor },
  { id: 'snapshots', label: 'Snapshots', Icon: Camera },
]

const REFRESH_MS = 3000

type Action = 'start' | 'stop' | 'restart'

/** A VM's or container's page (`/environments/<name>[/<tab>]`): the detail iframe of the environment
 * core's page for it, under the core's breadcrumbs. What it is, controlling it, its terminal, screen
 * (VMs, and containers of a desktop image) and snapshots. What changes it is told to the core's page, which
 * lists it. */
export function VmPage({ name, tab }: { name: string; tab: VmTab }) {
  const load = useCallback(() => api<Vm>(`vms/${name}`), [name])
  const { data: vm, setData: setVm, error: loadError, missing, reload } = usePolling(load, REFRESH_MS)
  const [busy, setBusy] = useState<Action | 'delete' | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [deleting, setDeleting] = useState(false)
  const [resizing, setResizing] = useState(false)
  const changed = () => tellCore({ type: 'brxsys-environment:changed', name })

  const act = async (action: Action) => {
    setBusy(action)
    setActionError(null)
    try {
      setVm(await api<Vm>(`vms/${name}/state`, { method: 'PUT', body: { action } }))
      changed()
    } catch (err) {
      setActionError(errorMessage(err))
    } finally {
      setBusy(null)
    }
  }

  const remove = async () => {
    setBusy('delete')
    setActionError(null)
    try {
      await api(`vms/${name}`, { method: 'DELETE' })
      tellCore({ type: 'brxsys-environment:deleted', name })
      setDeleting(false)
      setBusy(null)
    } catch (err) {
      setActionError(errorMessage(err))
      setDeleting(false)
      setBusy(null)
    }
  }

  if (missing) {
    return (
      <Container className="vm-page">
        <EmptyState
          className="not-found"
          icon={<MonitorOff />}
          title={`There's no environment called ${name}`}
        />
      </Container>
    )
  }

  const status = vm?.status
  const made = vm !== null && status !== 'creating' && status !== 'failed'
  const changing = status === 'starting' || status === 'stopping'
  const container = vm?.type === 'container'
  // Until it's loaded, the screen's tab is left out rather than shown and taken away again.
  const tabs = TABS.filter(({ id }) => id !== 'screen' || (vm?.desktop ?? false))

  return (
    // The terminal and the screen want the room: on short screens (a phone in landscape, or with
    // the keyboard open) the header goes there. The core's page above shows the name and status.
    <Container className={tab === 'overview' ? 'vm-page' : 'vm-page vm-page--live'}>
      <header className="bx-page-header vm-header">
        <div className="bx-page-header-text">
          {vm && made && (
            <p className="bx-lead">
              {[container ? 'Container' : 'VM', vm.image, resourcesOf(vm)].filter(Boolean).join(' · ')}
            </p>
          )}
        </div>
        {vm && (
          <div className="bx-page-header-actions">
            {made && status !== 'running' && (
              <Button
                variant="primary"
                icon={<Play />}
                loading={busy === 'start'}
                disabled={busy !== null || changing}
                onClick={() => void act('start')}
              >
                Start
              </Button>
            )}
            {status === 'running' && (
              <>
                <Button
                  icon={<Square />}
                  loading={busy === 'stop'}
                  disabled={busy !== null}
                  onClick={() => void act('stop')}
                >
                  Stop
                </Button>
                <Button
                  icon={<RotateCcw />}
                  loading={busy === 'restart'}
                  disabled={busy !== null}
                  onClick={() => void act('restart')}
                >
                  Restart
                </Button>
              </>
            )}
            {made && (
              <Button icon={<Gauge />} disabled={busy !== null} onClick={() => setResizing(true)}>
                Resources
              </Button>
            )}
            {status !== 'creating' && (
              <Button
                variant="soft-danger"
                icon={<Trash2 />}
                disabled={busy !== null}
                onClick={() => setDeleting(true)}
              >
                Delete
              </Button>
            )}
          </div>
        )}
      </header>

      {loadError && <Banner title={`Couldn't load ${name}`}>{loadError}</Banner>}
      {actionError && <Banner title="That didn't work">{actionError}</Banner>}

      <Nav aria-label={`${name} sections`} className="vm-tabs">
        {tabs.map(({ id, label, Icon }) => (
          <NavItem
            key={id}
            icon={<Icon />}
            active={tab === id}
            onClick={() =>
              navigate(id === 'overview' ? `/environments/${name}` : `/environments/${name}/${id}`)
            }
          >
            {label}
          </NavItem>
        ))}
      </Nav>

      <div className="vm-body">
        {vm === null && !loadError && (
          <div className="loading">
            <span className="bx-spinner" aria-label="Loading" />
          </div>
        )}
        {vm && tab === 'overview' && <Overview vm={vm} />}
        {vm && tab === 'terminal' && (
          <Live vm={vm} what="terminal" icon={<SquareTerminal />} needsAgent>
            <Terminal name={name} />
          </Live>
        )}
        {vm && tab === 'screen' && vm.desktop && <VmScreen vm={vm} />}
        {vm && tab === 'screen' && !vm.desktop && (
          <EmptyState
            icon={<MonitorOff />}
            title="This container has no screen"
            description="Only containers made from a desktop image have one. Use its terminal, or make one from Debian 13 desktop."
          />
        )}
        {vm && tab === 'snapshots' && made && <Snapshots vm={vm} onChanged={reload} />}
        {vm && tab === 'snapshots' && !made && (
          <EmptyState icon={<Camera />} title="Snapshots can be taken once it's made" />
        )}
      </div>

      {vm && made && resizing && (
        <ResourcesModal
          vm={vm}
          onClose={() => setResizing(false)}
          onChanged={(next) => {
            setVm(next)
            changed()
          }}
        />
      )}

      <Modal
        open={deleting}
        onClose={() => busy === null && setDeleting(false)}
        icon={<Trash2 />}
        tone="rose"
        title={`Delete ${name}?`}
        description="Its files are deleted with it, and it can't be undone."
        actions={
          <>
            <Button variant="ghost" disabled={busy !== null} onClick={() => setDeleting(false)}>
              Cancel
            </Button>
            <Button variant="danger" loading={busy === 'delete'} onClick={() => void remove()}>
              Delete
            </Button>
          </>
        }
      />
    </Container>
  )
}

function Overview({ vm }: { vm: Vm }) {
  if (vm.status === 'failed') {
    return <Banner title="It couldn't be made">{vm.error}</Banner>
  }
  return (
    <Card>
      <DescriptionList
        items={[
          ...(vm.status === 'creating'
            ? [{ label: 'Progress', value: vm.progress ?? 'Starting…' }]
            : []),
          { label: 'Type', value: vm.type === 'container' ? 'Container' : 'Virtual machine' },
          { label: 'Image', value: vm.image ?? '–' },
          { label: 'Resources', value: resourcesOf(vm) || '–' },
          {
            label: 'Address',
            value: vm.addresses.length > 0 ? vm.addresses.join(', ') : '–',
            mono: vm.addresses.length > 0,
          },
          { label: 'Created', value: vm.created_at ? formatTimeAgo(vm.created_at) : '–' },
        ]}
      />
    </Card>
  )
}

/** A VM's or desktop container's screen once it runs, else why not: the Screen tab's content, and
 * all of the page with only the screen (`ScreenOnlyPage`). */
export function VmScreen({ vm }: { vm: Vm }) {
  const container = vm.type === 'container'
  return (
    <Live vm={vm} what="screen" icon={<Monitor />}>
      <Screen
        name={vm.name}
        // A container's proxy is up even when its desktop isn't, which then ends at once.
        unreachable={
          container
            ? "Its desktop isn't running. It starts again by itself: reconnect in a moment."
            : "Couldn't reach the screen."
        }
        // QEMU's VNC has no clipboard without something running in the guest.
        clipboard={container}
      />
    </Live>
  )
}

/** The terminal or the screen, once the VM or container is far enough for it. */
function Live({
  vm,
  what,
  icon,
  needsAgent = false,
  children,
}: {
  vm: Vm
  what: string
  icon: ReactNode
  needsAgent?: boolean
  children: ReactNode
}) {
  if (vm.status === 'creating') {
    return <EmptyState icon={icon} title={`The ${kindOf(vm)} is still being made`} />
  }
  if (vm.status === 'failed') {
    return <EmptyState icon={icon} title={`The ${kindOf(vm)} couldn't be made`} />
  }
  if (vm.status !== 'running') {
    return <EmptyState icon={icon} title={`Start the ${kindOf(vm)} to see its ${what}`} />
  }
  if (needsAgent && !vm.agent) {
    return (
      <EmptyState
        icon={<span className="bx-spinner" aria-hidden />}
        title="Waiting for it to boot"
        description={`The terminal opens once the ${kindOf(vm)} is up.`}
      />
    )
  }
  return children
}
