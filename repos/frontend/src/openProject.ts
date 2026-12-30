import { Graph } from './graph'
import { askFor, findProvider, type Known, type Problem, type System } from './open'
import { ProjectCommits } from './projectCommits'
import { readProject, type Project } from './projects'
import { ReviewList } from './reviewList'

export type View = 'reviews' | 'graph'

export type OpenProjectState = {
  provider: Known | null
  problem: Problem | null
  project: Project | null
  list: ReviewList | null
  graph: Graph | null
  commits: ProjectCommits | null
}

export class OpenProject {
  readonly address: string
  scrolledTo = 0
  openedReview: string | null = null
  private state: OpenProjectState = { provider: null, problem: null, project: null, list: null, graph: null, commits: null }
  private readonly listeners = new Set<() => void>()
  private leaving = new AbortController()
  private readonly system: System
  private readonly knownProvider: () => Known | null
  private readonly onListed: (addresses: string[]) => void

  constructor(system: System, address: string, knownProvider: () => Known | null, onListed: (addresses: string[]) => void) {
    this.system = system
    this.address = address
    this.knownProvider = knownProvider
    this.onListed = onListed
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  readonly rememberOpened = (address: string) => {
    this.openedReview = address
  }

  open(): () => void {
    this.leaving = new AbortController()
    void this.look()
    return () => this.leaving.abort()
  }

  retry() {
    this.show({ problem: null })
    void this.look()
  }

  retryAfterConnecting(view: View) {
    void this.askProject()
    void (view === 'graph' ? this.state.graph?.retry() : this.state.list?.retry())
  }

  async lookAgain(view: View) {
    if (!this.state.provider) return this.look()
    await Promise.all([this.askProject(), view === 'graph' ? this.state.graph?.refresh() : this.state.list?.refresh()])
  }

  private async look() {
    const { signal } = this.leaving
    if (!this.state.provider) {
      const known = this.knownProvider()
      const found = known ? { ok: true as const, provider: known } : await findProvider(this.system, this.address)
      if (signal.aborted) return
      if (!found.ok) return this.show({ problem: found.problem })
      const { provider } = found
      const list = provider.reviews ? new ReviewList(this.system, provider, this.address, this.onListed) : null
      const commits = provider.graph ? new ProjectCommits({ system: this.system, provider, address: this.address }) : null
      const graph = commits && new Graph(this.system, provider, this.address, commits)
      this.show({ provider, list, graph, commits, problem: null })
    }
    await this.askProject()
  }

  private async askProject() {
    const { signal } = this.leaving
    const { provider } = this.state
    if (!provider?.projects) return
    const answer = await askFor(this.system, provider, `project?url=${encodeURIComponent(this.address)}`, readProject, signal)
    if (answer.ok && !signal.aborted) this.show({ project: answer.value })
  }

  private show(more: Partial<OpenProjectState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}
