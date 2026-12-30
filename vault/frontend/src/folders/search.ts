import type { Entry, Folder } from '../api'
import { buildTree, withAncestors, type Tree } from './tree'

type Vault = { folders: Folder[]; entries: Entry[]; tree: Tree }

const withoutCase = (text: string) => text.normalize('NFKC').toLowerCase()

export const wordsOf = (query: string) => withoutCase(query).split(/\s+/).filter(Boolean)

export function searchTree({ folders, entries, tree }: Vault, query: string): Tree {
  const words = wordsOf(query)
  if (words.length === 0) return tree

  const folderOf = (entry: Entry) => tree.byId.get(entry.folder_id ?? 0) ?? null
  const found = entries.filter((entry) => {
    const { name, description, fields } = entry
    const texts = [name, description, ...fields.map((field) => field.name), folderOf(entry)?.path ?? '']
    const searched = texts.map(withoutCase)
    return words.every((word) => searched.some((text) => text.includes(word)))
  })
  const onTheWay = new Set(found.flatMap((entry) => withAncestors(folderOf(entry)).map(({ id }) => id)))
  return buildTree(
    folders.filter(({ id }) => onTheWay.has(id)),
    found,
  )
}
