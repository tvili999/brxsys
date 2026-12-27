import type { TreePage } from '../api'
import type { Tree } from '../tree'

/** The pages whose title has the query, the closest first; without one, the first pages. */
export function findPages(tree: Tree | null, query: string, limit = 8): TreePage[] {
  const words = query.trim().toLowerCase()
  const rank = ({ title }: TreePage) => {
    const at = title.toLowerCase().indexOf(words)
    if (at <= 0) return at
    return /[\p{L}\p{N}]/u.test(title[at - 1]) ? 2 : 1
  }
  return (tree?.pages ?? [])
    .map((page) => ({ page, rank: rank(page) }))
    .filter((found) => found.rank >= 0)
    .sort((a, b) => a.rank - b.rank)
    .slice(0, limit)
    .map((found) => found.page)
}

/** What's typed in the address field as an address, or null for words to find a page by. */
export function typedAddress(text: string): string | null {
  const typed = text.trim()
  if (!typed || /\s/.test(typed)) return null
  if (/^(https?:|mailto:|tel:|#\/page\/|api\/files\/)/i.test(typed)) return typed
  if (/^[\w+.-]+@[\w-]+(\.[\w-]+)+$/.test(typed)) return `mailto:${typed}`
  return /^[\w-]+(\.[\w-]+)*\.[a-z]{2,}(:\d+)?([/?#]|$)/i.test(typed) ? `https://${typed}` : null
}
