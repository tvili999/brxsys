import { packageUrl } from '@brxsys/client'

// What review providers answer (see ../../provider-api), checked: a provider can be anyone's.

export const PROVIDER_LABEL = 'brxsys.review-provider=1'

/** Without `discussions` it only has the changes. */
export type Provider = { name: string; addresses: string[]; projects: boolean; reviews: boolean; graph: boolean; discussions: boolean; commits: boolean; merging: boolean }

export type ReviewState = 'open' | 'draft' | 'merged' | 'closed'

export type Review = {
  title: string
  number: string
  state: ReviewState
  author: string
  source_branch: string
  target_branch: string
  url: string
  version: string
}

export type Change = 'added' | 'deleted' | 'renamed' | 'changed'

export type ChangedFile = {
  old_path: string
  new_path: string
  change: Change
  added: number | null
  removed: number | null
  /** Null when there's none, for the reason in `no_diff`. */
  diff: string | null
  no_diff: 'binary' | 'too_large' | null
  generated: boolean
}

export type Files = { version: string; files: ChangedFile[]; incomplete: boolean }

/** The answer isn't what the contract says. */
export class Nonsense extends Error {}

export type Fields = Record<string, unknown>

export function fields(data: unknown): Fields {
  if (typeof data !== 'object' || data === null) throw new Nonsense()
  return data as Fields
}

export function text(from: Fields, name: string): string {
  const value = from[name]
  if (typeof value !== 'string') throw new Nonsense()
  return value
}

export function oneOf<T extends string>(value: unknown, all: readonly T[]): T | null {
  return all.find((one) => one === value) ?? null
}

export const count = (value: unknown) => (typeof value === 'number' && value >= 0 ? Math.floor(value) : null)

function parseUrl(value: string, base?: string): URL | null {
  try {
    return new URL(value, base)
  } catch {
    return null
  }
}

/** An address a link may lead to: not `javascript:` or the like. */
export function webAddress(value: string): URL | null {
  const url = parseUrl(value.trim())
  return url && /^https?:$/.test(url.protocol) ? url : null
}

export function readProvider(data: unknown): Provider {
  const from = fields(data)
  if (!Array.isArray(from.addresses)) throw new Nonsense()
  return {
    name: text(from, 'name'),
    addresses: from.addresses.filter((address) => typeof address === 'string'),
    projects: from.projects === true,
    reviews: from.reviews === true,
    graph: from.graph === true,
    discussions: from.discussions === true,
    commits: from.commits === true,
    merging: from.merging === true,
  }
}

export function readReview(data: unknown): Review {
  const from = fields(data)
  return { ...readAbout(from), version: text(from, 'version') }
}

export function readAbout(from: Fields): Omit<Review, 'version'> {
  const state = oneOf(from.state, ['open', 'draft', 'merged', 'closed'])
  const url = webAddress(text(from, 'url'))
  if (!state || !url) throw new Nonsense()
  return {
    title: text(from, 'title'),
    number: text(from, 'number'),
    state,
    author: text(from, 'author'),
    source_branch: text(from, 'source_branch'),
    target_branch: text(from, 'target_branch'),
    url: url.href,
  }
}

export function readFiles(data: unknown): Files {
  const from = fields(data)
  if (!Array.isArray(from.files)) throw new Nonsense()
  return { version: text(from, 'version'), files: from.files.map(readFile), incomplete: from.incomplete === true }
}

function readFile(data: unknown): ChangedFile {
  const from = fields(data)
  const change = oneOf(from.change, ['added', 'deleted', 'renamed', 'changed'])
  if (!change) throw new Nonsense()
  return {
    old_path: text(from, 'old_path'),
    new_path: text(from, 'new_path'),
    change,
    added: count(from.added),
    removed: count(from.removed),
    diff: typeof from.diff === 'string' ? from.diff : null,
    no_diff: oneOf(from.no_diff, ['binary', 'too_large']),
    generated: from.generated === true,
  }
}

/** The sentence of an error answer, and the provider's page to connect an account, if that's it. */
export function readError(pkg: string, data: unknown): { error: string; connect: string | null } {
  const from = fields(data)
  const error = text(from, 'error')
  if (from.connect === undefined || from.connect === null) return { error, connect: null }
  const root = packageUrl(pkg)
  const page = parseUrl(packageUrl(pkg, text(from, 'connect')), 'http://system')
  // Only a page of the provider itself.
  if (!page || page.origin !== 'http://system' || !page.pathname.startsWith(root)) throw new Nonsense()
  return { error, connect: page.pathname + page.search + page.hash }
}
