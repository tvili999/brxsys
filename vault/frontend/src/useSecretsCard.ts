import { useLayoutEffect, useRef } from 'react'
import { focusRow } from './folders/rows'
import type { FolderNode } from './folders/tree'
import type { Vault } from './useVault'

export function useSecretsCard(vault: Vault) {
  const { tree, openFolders, place } = vault
  const treeRef = useRef<HTMLUListElement>(null)
  const placeAtStart = useRef(place)

  useLayoutEffect(() => {
    if (!placeAtStart.current) return
    window.scrollTo(0, placeAtStart.current.scroll)
    if (placeAtStart.current.row && treeRef.current) focusRow(treeRef.current, placeAtStart.current.row)
  }, [])

  return { treeRef, toggle: (folder: FolderNode) => openFolders.toggle(folder, tree) }
}
