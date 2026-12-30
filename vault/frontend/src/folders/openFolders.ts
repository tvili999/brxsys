import { useState } from 'react'
import type { FolderNode, Tree } from './tree'
import { withAncestors } from './tree'

export const OPEN_FOLDERS_KEY = 'vault.open-folders'

type KeyValueStorage = Pick<Storage, 'getItem' | 'setItem'>

export function readOpenFolders(storage: () => KeyValueStorage): Set<number> {
  try {
    const stored: unknown = JSON.parse(storage().getItem(OPEN_FOLDERS_KEY) ?? '[]')
    return new Set(Array.isArray(stored) ? stored.filter((id) => Number.isInteger(id)) : [])
  } catch {
    return new Set()
  }
}

export function rememberOpenFolders(storage: () => KeyValueStorage, open: Set<number>) {
  try {
    storage().setItem(OPEN_FOLDERS_KEY, JSON.stringify([...open]))
  } catch {
    return
  }
}

const browserStorage = () => window.localStorage

export function useOpenFolders() {
  const [open, setOpen] = useState(() => readOpenFolders(browserStorage))

  const change = (next: Set<number>, tree: Tree) => {
    const existing = new Set([...next].filter((id) => tree.byId.has(id)))
    setOpen(existing)
    rememberOpenFolders(browserStorage, existing)
  }

  return {
    isOpen: (folder: FolderNode) => open.has(folder.id),
    toggle: (folder: FolderNode, tree: Tree) => {
      const next = new Set(open)
      if (!next.delete(folder.id)) next.add(folder.id)
      change(next, tree)
    },
    reveal: (folder: FolderNode | null, tree: Tree) => {
      const around = withAncestors(folder).map(({ id }) => id)
      if (around.some((id) => !open.has(id))) change(new Set([...open, ...around]), tree)
    },
  }
}
