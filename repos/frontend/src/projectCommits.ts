import type { CommitFiles } from './commitLog'
import { readFiles } from './contract'
import { ask, type At, type Failed } from './discussions'
import { readProjectCommit, type ProjectCommit } from './history'

export type OpenedCommit = { state: 'loading' } | { state: 'ready'; commit: ProjectCommit } | { state: 'failed'; problem: Failed }

export type ProjectCommitsState = { commits: ReadonlyMap<string, OpenedCommit>; files: ReadonlyMap<string, CommitFiles> }

export class ProjectCommits {
  private state: ProjectCommitsState = { commits: new Map(), files: new Map() }
  private readonly listeners = new Set<() => void>()
  private readonly at: At

  constructor(at: At) {
    this.at = at
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  know(commit: ProjectCommit) {
    if (this.state.commits.get(commit.id)?.state !== 'ready') this.showCommit(commit.id, { state: 'ready', commit })
  }

  async open(id: string) {
    void this.openFiles(id)
    if (isThere(this.state.commits.get(id))) return
    this.showCommit(id, { state: 'loading' })
    const answer = await ask(this.at, `project/commits/${encodeURIComponent(id)}`, readProjectCommit)
    this.showCommit(id, answer.ok ? { state: 'ready', commit: answer.value } : { state: 'failed', problem: answer })
  }

  async openFiles(id: string) {
    if (isThere(this.state.files.get(id))) return
    this.showFiles(id, { state: 'loading' })
    const answer = await ask(this.at, `project/commits/${encodeURIComponent(id)}/files`, readFiles)
    this.showFiles(id, answer.ok ? { state: 'ready', files: answer.value } : { state: 'failed', problem: answer })
  }

  private showCommit(id: string, commit: OpenedCommit) {
    this.show({ commits: new Map(this.state.commits).set(id, commit) })
  }

  private showFiles(id: string, files: CommitFiles) {
    this.show({ files: new Map(this.state.files).set(id, files) })
  }

  private show(more: Partial<ProjectCommitsState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}

const isThere = (known: { state: string } | undefined) => known !== undefined && known.state !== 'failed'
