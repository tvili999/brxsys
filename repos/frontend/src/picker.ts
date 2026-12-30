import type { Host } from './hosts'
import { askFor, type System, type Trouble } from './open'
import { readProjects, type Project } from './projects'

export type HostProjects = { host: Host; isLoading: boolean; projects: Project[] | null; more: boolean; trouble: Trouble | null }

export type PickerState = { search: string; hosts: HostProjects[] }

const TYPING_MS = 250

export class Picker {
  private state: PickerState = { search: '', hosts: [] }
  private readonly listeners = new Set<() => void>()
  private readonly asking = new Map<string, AbortController>()
  private typing: ReturnType<typeof setTimeout> | undefined
  private readonly system: System

  constructor(system: System) {
    this.system = system
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  showHosts(hosts: Host[]) {
    const before = new Map(this.state.hosts.map((own) => [own.host.address, own]))
    const listed = hosts.map((host) => {
      const own = before.get(host.address)
      return own ? { ...own, host } : { host, isLoading: true, projects: null, more: false, trouble: null }
    })
    this.show({ hosts: listed })
    for (const { address } of hosts) if (!before.has(address)) void this.load(address)
  }

  search(text: string) {
    this.show({ search: text, hosts: this.state.hosts.map((own) => ({ ...own, isLoading: true })) })
    clearTimeout(this.typing)
    this.typing = setTimeout(() => this.state.hosts.forEach(({ host }) => void this.load(host.address)), TYPING_MS)
  }

  async load(address: string) {
    const own = this.state.hosts.find(({ host }) => host.address === address)
    if (!own) return
    this.asking.get(address)?.abort()
    const asking = new AbortController()
    this.asking.set(address, asking)
    this.showHost(address, { isLoading: true })
    const query = new URLSearchParams({ host: address })
    const text = this.state.search.trim()
    if (text) query.set('search', text)
    const answer = await askFor(this.system, own.host.provider, `projects?${query}`, readProjects, asking.signal)
    if (asking.signal.aborted) return
    if (answer.ok) this.showHost(address, { isLoading: false, trouble: null, ...answer.value })
    else this.showHost(address, { isLoading: false, trouble: answer.trouble, projects: null, more: false })
  }

  close() {
    clearTimeout(this.typing)
    this.asking.forEach((asking) => asking.abort())
    this.show({ search: '', hosts: [] })
  }

  private showHost(address: string, more: Partial<HostProjects>) {
    this.show({ hosts: this.state.hosts.map((own) => (own.host.address === address ? { ...own, ...more } : own)) })
  }

  private show(more: Partial<PickerState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}
