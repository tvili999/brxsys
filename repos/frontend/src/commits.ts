import { count, fields, Nonsense, text } from './contract'

export type Commit = { id: string; author: string; created_at: string; message: string; added: number | null; removed: number | null }

export type Commits = { version: string; commits: Commit[] }

export function readCommit(data: unknown): Commit {
  const from = fields(data)
  const id = text(from, 'id')
  if (!id) throw new Nonsense()
  return {
    id,
    author: text(from, 'author'),
    created_at: text(from, 'created_at'),
    message: text(from, 'message'),
    added: count(from.added),
    removed: count(from.removed),
  }
}

export function readCommits(data: unknown): Commits {
  const from = fields(data)
  if (!Array.isArray(from.commits)) throw new Nonsense()
  return { version: text(from, 'version'), commits: from.commits.map(readCommit) }
}

const SHORT_ID = 8

export const shortId = (id: string) => id.slice(0, SHORT_ID)

export type Shown =
  | { kind: 'all' }
  | { kind: 'waiting' }
  | { kind: 'gone'; id: string }
  | { kind: 'commit'; commit: Commit; number: number }

export function whatIsShown(picked: string | null, commits: Commit[] | null, failed: boolean): Shown {
  if (picked === null || (commits === null && failed)) return { kind: 'all' }
  if (commits === null) return { kind: 'waiting' }
  const at = commits.findIndex(({ id }) => id === picked)
  return at < 0 ? { kind: 'gone', id: picked } : { kind: 'commit', commit: commits[at], number: at + 1 }
}

export type Step = { to: string | null }

export function stepFrom(shown: Shown, commits: Commit[] | null, by: 1 | -1): Step | null {
  if (commits === null || shown.kind === 'waiting') return null
  const number = (shown.kind === 'commit' ? shown.number : 0) + by
  if (number < 0 || number > commits.length) return null
  return { to: number === 0 ? null : commits[number - 1].id }
}

const CLOCK = { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const

export const writtenAt = (at: string, now = new Date()) => said(at, now, CLOCK)

export const writtenOn = (at: string, now = new Date()) => said(at, now, {})

function said(at: string, now: Date, clock: Partial<typeof CLOCK>): string | null {
  const time = new Date(at)
  if (Number.isNaN(time.getTime())) return null
  const year = time.getFullYear() === now.getFullYear() ? undefined : 'numeric'
  return time.toLocaleString('en-US', { year, month: 'short', day: 'numeric', ...clock })
}
