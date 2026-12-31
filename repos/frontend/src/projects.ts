import { count, fields, Nonsense, text, webAddress } from './contract'

export type Project = { address: string; name: string; group: string; openReviews: number | null; activeAt: string | null }

export type ProjectList = { projects: Project[]; more: boolean }

export function plainAddress(value: string): string | null {
  const url = webAddress(value)
  const path = url?.pathname.replace(/\/+$/, '')
  return url && path ? url.origin + path : null
}

export function readProject(data: unknown): Project {
  const from = fields(data)
  const address = plainAddress(text(from, 'url'))
  const name = text(from, 'name').trim()
  if (!address || !name) throw new Nonsense()
  const activeAt = typeof from.active_at === 'string' && !Number.isNaN(Date.parse(from.active_at)) ? from.active_at : null
  return { address, name, group: text(from, 'group'), openReviews: count(from.open_reviews), activeAt }
}

export function readProjects(data: unknown): ProjectList {
  const from = fields(data)
  if (!Array.isArray(from.projects)) throw new Nonsense()
  const byAddress = new Map(from.projects.map(readProject).map((project) => [project.address, project]))
  return { projects: [...byAddress.values()], more: from.more === true }
}

export function nameOf(address: string): string {
  const path = plainAddress(address)?.split('/')
  return path?.at(-1) || address
}
