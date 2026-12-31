import type { Favorite, Favorites, Named } from './favorites'
import { hostOf, type Host } from './hosts'
import type { LastNumbers, Numbers } from './numbers'
import { askFor, askWhatItIs, type Known, type System, type Trouble } from './open'
import { readProject, type Project } from './projects'

export type HomeState = {
  favorites: Favorite[] | null
  problem: 'signed-out' | 'unanswered' | null
  removed: Favorite[]
  isUnsaved: boolean
  providers: Known[]
  silent: string[]
  isLookingForHosts: boolean
  numbers: ReadonlyMap<string, Numbers>
  hostTroubles: ReadonlyMap<string, Trouble>
  projectTroubles: ReadonlyMap<string, Trouble>
}

export type Timing = { now: () => number; wait: (ms: number) => Promise<void> }

const timing: Timing = {
  now: () => Date.now(),
  wait: (ms) => new Promise((done) => setTimeout(done, ms)),
}

export const UNDO_MS = 6000
const FRESH_MS = 5 * 60_000
const ASKED_AT_ONCE = 2

const isOfHost = ({ kind }: Trouble) => kind === 'connect' || kind === 'unreachable'

function without<V>(all: ReadonlyMap<string, V>, ...keys: string[]): ReadonlyMap<string, V> {
  const left = new Map(all)
  keys.forEach((key) => left.delete(key))
  return left
}

export class Home {
  private state: HomeState = {
    favorites: null,
    problem: null,
    removed: [],
    isUnsaved: false,
    providers: [],
    silent: [],
    isLookingForHosts: true,
    numbers: new Map(),
    hostTroubles: new Map(),
    projectTroubles: new Map(),
  }
  private readonly listeners = new Set<() => void>()
  private readonly asked = new Map<string, { at: number; host: string }>()
  private readonly asking = new Map<string, string>()
  private leaving = new AbortController()
  private isOpen = false
  private changes = 0
  private saving: Promise<void> = Promise.resolve()
  private looks = 0
  private lastNumbers: LastNumbers | null = null
  private readonly system: System
  private readonly saved: Favorites
  private readonly numbersOf: () => LastNumbers
  private readonly timing: Timing

  constructor(system: System, saved: Favorites, numbersOf: () => LastNumbers, time: Timing = timing) {
    this.system = system
    this.saved = saved
    this.numbersOf = numbersOf
    this.timing = time
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  open(): () => void {
    this.isOpen = true
    this.leaving = new AbortController()
    this.retry()
    return () => {
      this.isOpen = false
      this.leaving.abort()
    }
  }

  async refresh() {
    await this.saving
    const before = this.changes
    try {
      const favorites = await this.saved.list()
      if (before !== this.changes) return
      if (!this.lastNumbers) {
        this.lastNumbers = this.numbersOf()
        this.show({ numbers: this.lastNumbers.read() })
      }
      const isBack = ({ address }: Favorite) => favorites.some((favorite) => favorite.address === address)
      this.show({ favorites, removed: this.state.removed.filter((favorite) => !isBack(favorite)), problem: null })
    } catch {
      if (this.state.problem !== 'signed-out') this.show({ problem: 'unanswered' })
    }
    this.askMore()
  }

  async findHosts() {
    const mine = ++this.looks
    this.show({ isLookingForHosts: true })
    const packages = await this.system.providers().catch(() => undefined)
    if (mine !== this.looks) return
    if (packages === null) return this.show({ isLookingForHosts: false, problem: 'signed-out' })
    if (!packages) return this.show({ isLookingForHosts: false, silent: ['brxsys'] })
    this.show({ providers: this.state.providers.filter(({ pkg }) => packages.includes(pkg)) })
    const silent: string[] = []
    const ask = async (pkg: string) => {
      const provider = await askWhatItIs(this.system, pkg)
      if (mine !== this.looks) return
      if (!provider) return void silent.push(pkg)
      this.show({ providers: [...this.state.providers.filter((other) => other.pkg !== pkg), provider] })
      this.askMore()
    }
    await Promise.all(packages.map(ask))
    if (mine === this.looks) this.show({ isLookingForHosts: false, silent: silent.sort() })
  }

  lookAgain() {
    void this.refresh()
    for (const [host, { kind }] of this.state.hostTroubles) {
      const isAsked = [...this.asking.values()].includes(host)
      const favorite = this.state.favorites?.find(({ address }) => this.hostOf(address)?.address === host)
      if (kind === 'unreachable' && favorite && !isAsked) void this.ask(favorite.address, this.hostOf(favorite.address)!)
    }
  }

  retry() {
    this.forgetTroubles(() => true)
    this.show({ hostTroubles: new Map() })
    void this.refresh()
    void this.findHosts()
  }

  retryHost(host: string) {
    this.forgetTroubles((address) => this.hostOf(address)?.address === host)
    this.show({ hostTroubles: without(this.state.hostTroubles, host) })
    this.askMore()
  }

  hostOf(address: string): Host | null {
    return hostOf(address, this.state.providers)
  }

  meet(address: string, project: Project) {
    const favorite = this.state.favorites?.find((other) => other.address === address)
    if (favorite) this.follow(favorite, project)
  }

  toggle(project: Named) {
    const favorite = this.state.favorites?.find(({ address }) => address === project.address)
    if (favorite) this.remove(favorite)
    else this.add(project)
  }

  add(project: Named) {
    const { favorites, removed } = this.state
    if (!favorites) return
    const before = removed.find(({ address }) => address === project.address)
    const { address, name, group } = project
    const last = Math.max(0, ...favorites.map(({ addedAt }) => addedAt))
    const favorite = { address, name, group, addedAt: before?.addedAt ?? Math.max(last + 1, this.timing.now()) }
    this.show({
      favorites: [...favorites.filter((other) => other.address !== address), favorite].sort((a, b) => a.addedAt - b.addedAt),
      removed: removed.filter((other) => other.address !== address),
    })
    this.save(async () => {
      const { addedAt } = await this.saved.add(favorite, before?.addedAt ?? null)
      this.show({ favorites: this.state.favorites?.map((other) => (other.address === address ? { ...other, addedAt } : other)) ?? null })
    })
    this.askMore()
  }

  private remove(favorite: Favorite) {
    const isOther = ({ address }: Favorite) => address !== favorite.address
    this.show({ favorites: this.state.favorites!.filter(isOther), removed: [...this.state.removed.filter(isOther), favorite] })
    this.save(() => this.saved.remove(favorite.address))
    void this.timing.wait(UNDO_MS).then(() => {
      this.show({ removed: this.state.removed.filter((other) => other !== favorite) })
    })
  }

  private follow(favorite: Favorite, project: Project) {
    const { address, name, group } = project
    if (favorite.address === address && favorite.name === name && favorite.group === group) return
    const others = this.state.favorites!.filter((other) => other.address !== address || other === favorite)
    this.show({ favorites: others.map((other) => (other === favorite ? { address, name, group, addedAt: favorite.addedAt } : other)) })
    this.save(() => this.saved.follow(favorite.address, project))
  }

  private save(send: () => Promise<void>) {
    this.changes++
    this.saving = this.saving.then(send).then(
      () => this.show({ isUnsaved: false }),
      () => {
        this.show({ isUnsaved: true })
        void this.refresh()
      },
    )
  }

  private askMore() {
    if (!this.isOpen) return
    for (const { address } of this.state.favorites ?? []) {
      const host = this.hostOf(address)
      if (!host || this.asking.has(address) || this.isFresh(address, host.address)) continue
      if (this.state.hostTroubles.has(host.address)) continue
      const busy = [...this.asking.values()].filter((other) => other === host.address)
      if (busy.length < ASKED_AT_ONCE) void this.ask(address, host)
    }
  }

  private isFresh(address: string, host: string): boolean {
    const asked = this.asked.get(address)
    return asked !== undefined && asked.host === host && this.timing.now() - asked.at < FRESH_MS
  }

  private async ask(address: string, host: Host) {
    const { signal } = this.leaving
    this.asking.set(address, host.address)
    const answer = await askFor(this.system, host.provider, `project?url=${encodeURIComponent(address)}`, readProject, signal)
    this.asking.delete(address)
    if (!signal.aborted) {
      if (answer.ok) this.learn(address, host.address, answer.value)
      else this.learnTrouble(address, host.address, answer.trouble)
    }
    this.askMore()
  }

  private learn(address: string, host: string, project: Project) {
    this.asked.set(address, { at: this.timing.now(), host }).set(project.address, { at: this.timing.now(), host })
    const { openReviews, activeAt } = project
    this.show({
      numbers: new Map(without(this.state.numbers, address)).set(project.address, { openReviews, activeAt }),
      hostTroubles: without(this.state.hostTroubles, host),
      projectTroubles: without(this.state.projectTroubles, address, project.address),
    })
    this.meet(address, project)
    this.keepNumbers()
  }

  private learnTrouble(address: string, host: string, trouble: Trouble) {
    if (isOfHost(trouble)) {
      this.show({ hostTroubles: new Map(this.state.hostTroubles).set(host, trouble) })
      return
    }
    this.asked.set(address, { at: this.timing.now(), host })
    this.show({ projectTroubles: new Map(this.state.projectTroubles).set(address, trouble) })
  }

  private forgetTroubles(isMeant: (address: string) => boolean) {
    const meant = [...this.state.projectTroubles.keys()].filter(isMeant)
    meant.forEach((address) => this.asked.delete(address))
    this.show({ projectTroubles: without(this.state.projectTroubles, ...meant) })
  }

  private keepNumbers() {
    const { favorites, numbers } = this.state
    const known = (favorites ?? []).flatMap(({ address }): [string, Numbers][] => {
      const own = numbers.get(address)
      return own ? [[address, own]] : []
    })
    this.lastNumbers?.keep(new Map(known))
  }

  private show(more: Partial<HomeState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}
