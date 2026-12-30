import { EVERY_OPEN_ONE, LISTED_STATES, type Filter } from './reviews'
import { oneOf } from './contract'

export type ReviewPlace = { kind: 'review'; address: string; commit: string | null; project: string | null }

export type ProjectPlace = { kind: 'project'; project: string; filter: Filter }

export type GraphPlace = { kind: 'graph'; project: string; branch: string | null }

export type CommitPlace = { kind: 'commit'; project: string; commit: string; file: string | null }

export type Place = { kind: 'projects' } | ProjectPlace | GraphPlace | CommitPlace | ReviewPlace

export const PROJECTS: Place = { kind: 'projects' }

function decoded(value: string): string {
  try {
    return decodeURIComponent(value)
  } catch {
    return value
  }
}

function readUnderProject(whole: string): Place {
  const from = new URLSearchParams(whole)
  const project = from.get('project')!.trim()
  const address = from.get('review')?.trim()
  if (address) return { kind: 'review', address, commit: from.get('commit') || null, project: project || null }
  if (!project) return PROJECTS
  const commit = from.get('commit')?.trim()
  if (commit) return { kind: 'commit', project, commit, file: from.get('file') || null }
  if (from.get('view') === 'graph') return { kind: 'graph', project, branch: from.get('branch') || null }
  const state = oneOf(from.get('state'), LISTED_STATES) ?? EVERY_OPEN_ONE.state
  return { kind: 'project', project, filter: { state, search: from.get('search')?.trim() ?? '' } }
}

export function readHash(hash: string): Place {
  const whole = hash.replace(/^#/, '')
  if (whole.startsWith('project=')) return readUnderProject(whole)
  const [, address, commit] = /^(.*)&commit=([^&]+)$/.exec(whole) ?? [null, whole, null]
  if (!address) return PROJECTS
  return { kind: 'review', address: decoded(address), commit: commit && decoded(commit), project: null }
}

export function writeHash(place: Place): string {
  if (place.kind === 'projects') return ''
  if (place.kind === 'project') {
    const { state, search } = place.filter
    const query = new URLSearchParams({ project: place.project })
    if (state !== EVERY_OPEN_ONE.state) query.set('state', state)
    if (search) query.set('search', search)
    return query.toString()
  }
  if (place.kind === 'graph') {
    const { project, branch } = place
    return new URLSearchParams({ project, view: 'graph', ...(branch !== null && { branch }) }).toString()
  }
  if (place.kind === 'commit') {
    const { project, commit, file } = place
    return new URLSearchParams({ project, commit, ...(file !== null && { file }) }).toString()
  }
  const { address, commit, project } = place
  if (project !== null) return new URLSearchParams({ project, review: address, ...(commit !== null && { commit }) }).toString()
  const start = encodeURIComponent(address)
  return commit === null ? start : `${start}&commit=${encodeURIComponent(commit)}`
}

export function urlOf(place: Place, { pathname }: Pick<Location, 'pathname'> = window.location): string {
  const [, name] = /^\/pkg\/([^/]+)\//.exec(pathname) ?? []
  return `${name ? `/pages/${name}/` : pathname}#${writeHash(place)}`
}

export function goTo(place: Place) {
  window.location.hash = writeHash(place)
}

export function stayAt(place: Place) {
  window.history.replaceState(window.history.state, '', `#${writeHash(place)}`)
}
