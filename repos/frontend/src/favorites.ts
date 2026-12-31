import { fields, Nonsense, text } from './contract'
import type { Project } from './projects'

export type Favorite = Pick<Project, 'address' | 'name' | 'group'> & { addedAt: number }

export type Named = Pick<Project, 'address' | 'name' | 'group'>

export type Favorites = {
  list: () => Promise<Favorite[]>
  add: (project: Named, addedAt: number | null) => Promise<Favorite>
  follow: (from: string, project: Named) => Promise<void>
  remove: (address: string) => Promise<void>
}

type Fetch = (path: string, init?: RequestInit) => Promise<Response>

const PATH = 'api/favorites'
const TIMEOUT_MS = 20_000

function readFavorite(data: unknown): Favorite {
  const from = fields(data)
  if (typeof from.added_at !== 'number') throw new Nonsense()
  return { address: text(from, 'address'), name: text(from, 'name'), group: text(from, 'group'), addedAt: from.added_at }
}

const named = ({ address, name, group }: Named) => ({ address, name, group })

export function favoritesOf(fetch: Fetch): Favorites {
  const send = async (path: string, method: string, body?: unknown) => {
    const headers = { 'Content-Type': 'application/json' }
    const response = await fetch(path, { method, headers, body: JSON.stringify(body), signal: AbortSignal.timeout(TIMEOUT_MS) })
    if (!response.ok && !(response.status === 404 && path === `${PATH}/known`)) throw new Error(`the favorites answered ${response.status}`)
    return response
  }
  return {
    async list() {
      const all: unknown = await (await send(PATH, 'GET')).json()
      if (!Array.isArray(all)) throw new Nonsense()
      return all.map(readFavorite)
    },
    async add(project, addedAt) {
      return readFavorite(await (await send(PATH, 'PUT', { ...named(project), added_at: addedAt })).json())
    },
    async follow(from, project) {
      await send(`${PATH}/known`, 'PUT', { ...named(project), from })
    },
    async remove(address) {
      await send(`${PATH}?address=${encodeURIComponent(address)}`, 'DELETE')
    },
  }
}
