import { fields, Nonsense, oneOf, readError, text, webAddress, type Fields } from './contract'
import { TIMEOUT_MS, type Change, type Known, type System } from './open'

// A merge request's discussions as the provider answers them (see ../../provider-api), checked.

export type Side = 'old' | 'new'
/** A line by its number on a side of the change. */
export type End = { side: Side; line: number }

export type Place = {
  version: string
  old_path: string
  new_path: string
  /** Null on the whole file. */
  lines: { start: End; end: End } | null
}

export type Comment = { id: string; author: string; mine: boolean; body: string; created_at: string }

export type Discussion = {
  id: string
  /** Null on the whole merge request. */
  place: Place | null
  outdated: boolean
  resolvable: boolean
  resolved: boolean
  comments: Comment[]
}

export type Discussions = {
  me: string
  may: { comment: boolean; resolve: boolean }
  /** Null when they may comment. */
  why_not: string | null
  /** What relative addresses in the comments are under. */
  base: string
  discussions: Discussion[]
}

export const flag = (from: Fields, name: string) => from[name] === true

function readEnd(data: unknown): End {
  const { side, line } = fields(data)
  const known = oneOf(side, ['old', 'new'])
  if (!known || typeof line !== 'number' || !Number.isInteger(line) || line < 1) throw new Nonsense()
  return { side: known, line }
}

export function readPlace(data: unknown): Place {
  const from = fields(data)
  const lines = from.lines === undefined || from.lines === null ? null : fields(from.lines)
  return {
    version: text(from, 'version'),
    old_path: text(from, 'old_path'),
    new_path: text(from, 'new_path'),
    lines: lines && { start: readEnd(lines.start), end: readEnd(lines.end) },
  }
}

export function readComment(data: unknown): Comment {
  const from = fields(data)
  return {
    id: text(from, 'id'),
    author: text(from, 'author'),
    mine: flag(from, 'mine'),
    body: text(from, 'body'),
    created_at: text(from, 'created_at'),
  }
}

export function readDiscussion(data: unknown): Discussion {
  const from = fields(data)
  if (!Array.isArray(from.comments) || from.comments.length === 0) throw new Nonsense()
  return {
    id: text(from, 'id'),
    place: from.place === undefined || from.place === null ? null : readPlace(from.place),
    outdated: flag(from, 'outdated'),
    resolvable: flag(from, 'resolvable'),
    resolved: flag(from, 'resolved'),
    comments: from.comments.map(readComment),
  }
}

export function readDiscussions(data: unknown): Discussions {
  const from = fields(data)
  const may = fields(from.may)
  if (!Array.isArray(from.discussions)) throw new Nonsense()
  return {
    me: text(from, 'me'),
    may: { comment: flag(may, 'comment'), resolve: flag(may, 'resolve') },
    why_not: flag(may, 'comment') ? null : (typeof from.why_not === 'string' && from.why_not) || 'You can only read the comments here.',
    base: webAddress(text(from, 'base'))?.href ?? '',
    discussions: from.discussions.map(readDiscussion),
  }
}

/** An opened merge request: whom to ask about it. */
export type At = { system: System; provider: Known; address: string }

export type Failed = {
  ok: false
  said: string
  /** The provider's page to connect an account, when that's what's missing. */
  connect: string | null
  /** The change may have been made anyway. */
  unsure: boolean
  outdated?: true
}
export type Answered<T> = { ok: true; value: T } | Failed

/** Asks the provider for something at the merge request, or to change it. Never throws. */
export async function ask<T>(at: At, path: string, read: (data: unknown) => T, change?: Change, more: Record<string, string> = {}): Promise<Answered<T>> {
  const query = new URLSearchParams({ url: at.address.trim(), ...more })
  // Browsers repeat a request when the connection ends before the answer. The provider knows it by this.
  if (change?.method === 'POST') query.set('key', crypto.randomUUID())
  const { pkg } = at.provider
  const unsure = change !== undefined
  const nonsense = { ok: false, said: `${pkg} didn’t answer as a provider does.`, connect: null, unsure } as const
  let response: Response
  try {
    response = await at.system.ask(pkg, `/review/v1/${path}?${query}`, TIMEOUT_MS, change)
  } catch {
    return { ...nonsense, said: `${pkg} doesn’t answer.` }
  }
  try {
    const data: unknown = response.status === 204 ? null : await response.json()
    if (response.ok) return { ok: true, value: read(data) }
    const { error: said, connect } = readError(pkg, data)
    const isOutdated = flag(fields(data), 'outdated')
    return { ok: false, said, connect, unsure: unsure && flag(fields(data), 'unsure'), ...(isOutdated && { outdated: true }) }
  } catch {
    // Also the system, answering for a package that stopped, maybe in the middle of it.
    return nonsense
  }
}
