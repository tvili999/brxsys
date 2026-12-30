import { useToast } from '@brxsys/ui-kit'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { Entry } from './api'
import { nameOf } from './folders/dragging'
import type { FolderAction } from './folders/FolderMenu'
import { countOf, movedTo, type Place } from './folders/moving'
import { focusRow, folderRow, secretRow } from './folders/rows'
import type { FolderNode } from './folders/tree'
import { useDrag } from './folders/useDrag'
import { useFolderDialogs } from './folders/useFolderDialogs'
import { useMoveSecrets } from './folders/useMoveSecrets'
import type { Vault } from './useVault'

const SUCCESS_SHOWN_MS = 3_000
const FAILURE_SHOWN_MS = 10_000

const rowsOf = (secrets: Entry[]) => secrets.map(({ id }) => secretRow(id))

const rowsAround = ({ id, around }: Place) =>
  id === null ? [] : [id, ...around.map((folder) => folder.id)].map(folderRow)

export function useSecretsCard(vault: Vault) {
  const { tree, openFolders, search, selection, place } = vault
  const toast = useToast()
  const treeRef = useRef<HTMLUListElement>(null)
  const placeAtStart = useRef(place)
  const [changed, setChanged] = useState<{ rows: (string | null)[] } | null>(null)

  useLayoutEffect(() => {
    if (!placeAtStart.current) return
    window.scrollTo(0, placeAtStart.current.scroll)
    if (placeAtStart.current.row && treeRef.current) focusRow(treeRef.current, placeAtStart.current.row)
  }, [])

  useEffect(() => {
    if (changed && treeRef.current) focusRow(treeRef.current, ...changed.rows)
  }, [changed])

  const dialogs = useFolderDialogs({
    reload: vault.load,
    onDone: (row, opened, isNew) => {
      if (isNew) search.clear()
      openFolders.reveal(opened, tree)
      setChanged({ rows: [row] })
    },
  })

  const move = useMoveSecrets({
    secrets: selection.selected,
    reload: vault.load,
    onMoved: (moved, place) => {
      toast({ message: movedTo(countOf(moved), place) })
      selection.clear()
      setChanged({ rows: [...rowsAround(place), ...rowsOf(moved)] })
    },
  })

  const drag = useDrag({
    tree,
    selected: selection.selected,
    reload: vault.load,
    onMoved: (dragged, place) => {
      toast({ message: movedTo(nameOf(dragged), place), duration: SUCCESS_SHOWN_MS })
      if (dragged.kind === 'secrets' && dragged.secrets.some(selection.has)) selection.clear()
    },
    onFailed: (dragged, reason) =>
      toast({ tone: 'rose', message: `Couldn’t move ${nameOf(dragged)}: ${reason}`, duration: FAILURE_SHOWN_MS }),
  })

  const pick = (action: FolderAction, shown: FolderNode) => {
    const folder = tree.byId.get(shown.id) ?? shown
    if (action === 'new-secret') vault.newEntry(folder.id)
    else if (action === 'new-folder') dialogs.ask({ kind: 'create', parent: folder })
    else dialogs.ask({ kind: action, folder })
  }

  return {
    treeRef,
    dialogs,
    move,
    drag,
    pick,
    clearSelection: () => {
      selection.clear()
      setChanged({ rows: rowsOf(selection.selected) })
    },
    isOpen: search.isActive ? search.isOpen : openFolders.isOpen,
    toggle: (folder: FolderNode) => (search.isActive ? search.toggle(folder) : openFolders.toggle(folder, tree)),
    focusFirstRow: () => {
      if (treeRef.current) focusRow(treeRef.current, null)
    },
  }
}
