import { formatBytes } from '@brxsys/ui-kit'

export type InstanceType = 'virtual-machine' | 'container'

export type Vm = {
  name: string
  type: InstanceType
  /** Incus' status in lowercase, or `creating` and `failed` while it's being made. */
  status: string
  image: string | null
  cpus: number | null
  memory: number | null
  /** None for a container whose disk isn't limited. */
  disk: number | null
  addresses: string[]
  /** Whether it has booted far enough for a terminal (a container: as soon as it runs). */
  agent: boolean
  progress: string | null
  error: string | null
  /** Whether it has a screen: every VM, and the containers of a desktop image. */
  desktop: boolean
  created_at: string | null
}

/** `note`: what the create form says about it. */
export type Image = { id: string; name: string; types: InstanceType[]; note: string | null }

/** A kind of environment the create form offers. */
export type TypeInfo = {
  id: InstanceType
  name: string
  desktop: boolean
  /** Whether its disk size can be set: a container's only where the storage pool keeps to it. */
  disk_size: boolean
}

/** "VM" or "container", for sentences. */
export function kindOf(vm: Vm) {
  return vm.type === 'container' ? 'container' : 'VM'
}

const GIB = 1024 ** 3

/** A number input's value: an emptied one holds NaN (its `valueAsNumber`), which React won't take. */
export function numberValue(value: number) {
  return Number.isNaN(value) ? '' : value
}

/** Sizes are set in whole GB, so they're shown that way. */
function size(bytes: number) {
  return bytes % GIB === 0 ? `${bytes / GIB} GB` : formatBytes(bytes)
}

/** "2 CPUs · 4 GB memory · 20 GB disk" */
export function resourcesOf(vm: Vm) {
  return [
    vm.cpus !== null && `${vm.cpus} CPU${vm.cpus === 1 ? '' : 's'}`,
    vm.memory !== null && `${size(vm.memory)} memory`,
    vm.disk !== null && `${size(vm.disk)} disk`,
  ]
    .filter(Boolean)
    .join(' · ')
}
