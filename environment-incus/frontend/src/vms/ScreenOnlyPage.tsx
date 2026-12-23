import { EmptyState } from '@brxsys/ui-kit'
import { MonitorOff } from '@brxsys/ui-kit/icons'
import { useCallback } from 'react'
import { api } from '../api'
import { usePolling } from './usePolling'
import { VmScreen } from './VmPage'
import type { Vm } from './vm'

const REFRESH_MS = 3000

/** A VM's or desktop container's screen alone (`/environments/<name>/screen-only`, the provider
 * API's `screen_url`): the Screen tab's content and its toolbar, filling the frame, for other
 * packages' pages to embed. It gets its token from the embedding page, like the core's. One that's
 * stopped, still being made, missing or without a screen says so; it keeps asking, so the screen
 * connects by itself once it runs. */
export function ScreenOnlyPage({ name }: { name: string }) {
  const load = useCallback(() => api<Vm>(`vms/${name}`), [name])
  const { data: vm, error, missing } = usePolling(load, REFRESH_MS)

  let content
  if (missing) {
    content = (
      <EmptyState
        icon={<MonitorOff />}
        title={`There's no environment called ${name}`}
        description="Its screen shows here once it's made."
      />
    )
  } else if (vm === null) {
    content = error ? (
      <EmptyState icon={<MonitorOff />} title={`Couldn't load ${name}`} description={error} />
    ) : (
      <div className="loading">
        <span className="bx-spinner" aria-label="Loading" />
      </div>
    )
  } else if (!vm.desktop) {
    content = (
      <EmptyState
        icon={<MonitorOff />}
        title={`${name} has no screen`}
        description="Only VMs, and containers made from a desktop image, have one."
      />
    )
  } else {
    content = <VmScreen vm={vm} />
  }
  return <main className="screen-only">{content}</main>
}
