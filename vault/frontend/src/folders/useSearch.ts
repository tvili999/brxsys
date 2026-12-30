import { useMemo, useState } from 'react'
import type { Entry, Folder } from '../api'
import { searchTree, wordsOf } from './search'
import type { FolderNode, Tree } from './tree'

const NONE: ReadonlySet<number> = new Set()

export function useSearch(folders: Folder[], entries: Entry[] | null, tree: Tree) {
  const [query, setQuery] = useState('')
  const [closed, setClosed] = useState(NONE)
  const results = useMemo(
    () => searchTree({ folders, entries: entries ?? [], tree }, query),
    [folders, entries, tree, query],
  )

  const search = (next: string) => {
    setQuery(next)
    setClosed(NONE)
  }

  return {
    query,
    search,
    clear: () => search(''),
    isActive: wordsOf(query).length > 0,
    results,
    isOpen: (folder: FolderNode) => !closed.has(folder.id),
    toggle: (folder: FolderNode) => {
      const next = new Set(closed)
      if (!next.delete(folder.id)) next.add(folder.id)
      setClosed(next)
    },
  }
}

export type Search = ReturnType<typeof useSearch>
