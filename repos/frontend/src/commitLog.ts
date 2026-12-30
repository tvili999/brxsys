import { readCommit, readCommits, type Commit } from './commits'
import { readFiles, type Files } from './contract'
import { ask, type At, type Failed } from './discussions'

export type CommitFiles = { state: 'loading' } | { state: 'ready'; files: Files } | { state: 'failed'; problem: Failed }

export type LogState = {
  oldestFirst: Commit[] | null
  problem: Failed | null
  files: ReadonlyMap<string, CommitFiles>
}

type Counts = Pick<Commit, 'added' | 'removed'>

const COUNTED_AT_ONCE = 4
const FAILURES_TO_STOP = 3

const isCounted = ({ added, removed }: Counts) => added !== null || removed !== null

export class CommitLog {
  private state: LogState = { oldestFirst: null, problem: null, files: new Map() }
  private readonly listeners = new Set<() => void>()
  private readonly counts = new Map<string, Counts>()
  private readonly beingCounted = new Set<string>()
  private readonly uncountable = new Set<string>()
  private failuresInARow = 0
  private isListOpen = false
  private loads = 0
  private readonly at: At

  constructor(at: At) {
    this.at = at
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  async load(version: string) {
    const mine = ++this.loads
    const answer = await ask(this.at, 'commits', readCommits, undefined, { version })
    if (mine !== this.loads) return
    if (!answer.ok) return this.show({ problem: answer })
    this.show({ oldestFirst: answer.value.commits.map(this.withCounts), problem: null })
    this.countMore()
  }

  async openFiles(id: string) {
    const known = this.state.files.get(id)
    if (known && known.state !== 'failed') return
    this.showFiles(id, { state: 'loading' })
    const answer = await ask(this.at, `commits/${encodeURIComponent(id)}/files`, readFiles)
    this.showFiles(id, answer.ok ? { state: 'ready', files: answer.value } : { state: 'failed', problem: answer })
  }

  openList(): () => void {
    this.isListOpen = true
    this.failuresInARow = 0
    this.uncountable.clear()
    this.countMore()
    return () => {
      this.isListOpen = false
    }
  }

  private countMore() {
    while (this.isListOpen && this.beingCounted.size < COUNTED_AT_ONCE && this.failuresInARow < FAILURES_TO_STOP) {
      const next = this.state.oldestFirst?.findLast((commit) => !isCounted(commit) && !this.beingCounted.has(commit.id) && !this.uncountable.has(commit.id))
      if (!next) return
      void this.count(next.id)
    }
  }

  private async count(id: string) {
    this.beingCounted.add(id)
    const answer = await ask(this.at, `commits/${encodeURIComponent(id)}`, readCommit)
    this.beingCounted.delete(id)
    this.failuresInARow = answer.ok ? 0 : this.failuresInARow + 1
    if (answer.ok && isCounted(answer.value)) {
      this.counts.set(id, answer.value)
      this.show({ oldestFirst: this.state.oldestFirst?.map(this.withCounts) ?? null })
    } else this.uncountable.add(id)
    this.countMore()
  }

  private readonly withCounts = (commit: Commit): Commit => {
    const counts = this.counts.get(commit.id)
    if (!counts || isCounted(commit)) return commit
    return { ...commit, added: counts.added, removed: counts.removed }
  }

  private showFiles(id: string, files: CommitFiles) {
    this.show({ files: new Map(this.state.files).set(id, files) })
  }

  private show(more: Partial<LogState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}
