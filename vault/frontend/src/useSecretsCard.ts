import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { FolderAction } from './folders/FolderMenu'
import { focusRow } from './folders/rows'
import type { FolderNode } from './folders/tree'
import { useFolderDialogs } from './folders/useFolderDialogs'
import type { Vault } from './useVault'

export function useSecretsCard(vault: Vault) {
  const { tree, openFolders, place } = vault
  const treeRef = useRef<HTMLUListElement>(null)
  const placeAtStart = useRef(place)
  const [changed, setChanged] = useState<{ row: string | null } | null>(null)

  useLayoutEffect(() => {
    if (!placeAtStart.current) return
    window.scrollTo(0, placeAtStart.current.scroll)
    if (placeAtStart.current.row && treeRef.current) focusRow(treeRef.current, placeAtStart.current.row)
  }, [])

  useEffect(() => {
    if (changed && treeRef.current) focusRow(treeRef.current, changed.row)
  }, [changed])

  const dialogs = useFolderDialogs({
    reload: vault.load,
    onDone: (row, opened) => {
      openFolders.reveal(opened, tree)
      setChanged({ row })
    },
  })

  const pick = (action: FolderAction, folder: FolderNode) => {
    if (action === 'new-secret') vault.newEntry(folder.id)
    else if (action === 'new-folder') dialogs.ask({ kind: 'create', parent: folder })
    else dialogs.ask({ kind: action, folder })
  }

  return { treeRef, dialogs, pick, toggle: (folder: FolderNode) => openFolders.toggle(folder, tree) }
}
