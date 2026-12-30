import { readCommit, type Commit } from './commits'
import { fields, Nonsense, text, webAddress } from './contract'

export type Ref = { kind: 'branch' | 'tag'; name: string; commit: string }

export type Refs = { defaultBranch: string | null; all: Ref[] }

export type ProjectCommit = Commit & { parents: string[]; url: string }

export type HistoryPage = { commits: ProjectCommit[]; next: string | null }

function readNamed(kind: Ref['kind'], data: unknown): Ref[] {
  if (!Array.isArray(data)) throw new Nonsense()
  return data.map((one) => {
    const from = fields(one)
    return { kind, name: text(from, 'name'), commit: text(from, 'commit') }
  })
}

export function readRefs(data: unknown): Refs {
  const from = fields(data)
  const branches = readNamed('branch', from.branches)
  const wanted = from.default_branch
  const first = branches.filter(({ name }) => name === wanted)
  const others = branches.filter(({ name }) => name !== wanted)
  return { defaultBranch: first[0]?.name ?? null, all: [...first, ...others, ...readNamed('tag', from.tags)] }
}

export function readProjectCommit(data: unknown): ProjectCommit {
  const { parents, ...from } = fields(data)
  const url = webAddress(text(from, 'url'))
  if (!url || !Array.isArray(parents) || !parents.every((parent) => typeof parent === 'string')) throw new Nonsense()
  return { ...readCommit(from), parents: [...new Set<string>(parents)], url: url.href }
}

export function readHistoryPage(data: unknown): HistoryPage {
  const from = fields(data)
  if (!Array.isArray(from.commits)) throw new Nonsense()
  return { commits: from.commits.map(readProjectCommit), next: typeof from.next === 'string' && from.next ? from.next : null }
}

export const branchNamed = ({ all }: Refs, name: string) => all.find((ref) => ref.kind === 'branch' && ref.name === name) ?? null

export function sameRefs(a: Refs, b: Refs): boolean {
  const said = ({ defaultBranch, all }: Refs) => JSON.stringify([defaultBranch, ...all.map(({ kind, name, commit }) => `${kind} ${commit} ${name}`).sort()])
  return said(a) === said(b)
}

export const pathOfRefs = (project: string) => `project/refs?${new URLSearchParams({ url: project })}`

export function pathOfHistory(project: string, from: string | null, page: string | null): string {
  const query = new URLSearchParams({ url: project })
  if (from !== null) query.set('from', from)
  if (page !== null) query.set('page', page)
  return `project/commits?${query}`
}
