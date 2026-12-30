import { OURS, type Kept } from './kept'
import type { Project } from './projects'

export type Numbers = Pick<Project, 'openReviews' | 'activeAt'>

export type LastNumbers = { read: () => Map<string, Numbers>; keep: (all: ReadonlyMap<string, Numbers>) => void }

export function lastNumbers(kept: Kept | null, user: number): LastNumbers {
  const key = `${OURS}projects.${user}`
  return {
    read() {
      try {
        const all: unknown = JSON.parse(kept?.getItem(key) ?? '[]')
        return new Map(Array.isArray(all) ? all.filter(isEntry) : [])
      } catch {
        return new Map()
      }
    },
    keep(all) {
      try {
        kept?.setItem(key, JSON.stringify([...all]))
      } catch {
        return
      }
    },
  }
}

function isEntry(entry: unknown): entry is [string, Numbers] {
  if (!Array.isArray(entry) || typeof entry[0] !== 'string') return false
  const { openReviews, activeAt } = (entry[1] ?? {}) as Partial<Numbers>
  return (openReviews === null || typeof openReviews === 'number') && (activeAt === null || typeof activeAt === 'string')
}
