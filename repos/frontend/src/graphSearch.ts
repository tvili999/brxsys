import type { Row } from './lanes'
import { splitMessage } from './message'
import { plain } from './tree'

const IS_START_OF_A_HASH = /^[\da-f]{4,64}$/

export type Search = { text: string; matches: string[]; current: string | null }

export const NO_SEARCH: Search = { text: '', matches: [], current: null }

export function findIn(rows: Row[], text: string): string[] {
  const wanted = plain(text.trim())
  if (!wanted) return []
  const isHash = IS_START_OF_A_HASH.test(wanted)
  const fits = ({ commit: { id, author, message } }: Row) =>
    plain(splitMessage(message).title ?? '').includes(wanted) || plain(author).includes(wanted) || (isHash && id.toLowerCase().startsWith(wanted))
  return rows.filter(fits).map(({ commit }) => commit.id)
}

export function searchIn(rows: Row[], text: string, before: string | null): Search {
  const matches = findIn(rows, text)
  const current = before !== null && matches.includes(before) ? before : (matches[0] ?? null)
  return { text, matches, current }
}

export function stepThrough(search: Search, by: 1 | -1): Search {
  const { matches, current } = search
  if (matches.length === 0) return search
  const at = matches.indexOf(current ?? '') + by
  return { ...search, current: matches[(at + matches.length) % matches.length] }
}
