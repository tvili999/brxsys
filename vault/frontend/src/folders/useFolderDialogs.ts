import { useRef, useState } from 'react'
import { api, errorMessage, type Folder } from '../api'
import { createFolder, moveFolder } from './requests'
import { folderRow } from './rows'
import type { FolderNode } from './tree'

export type FolderDialog =
  | { kind: 'create'; parent: FolderNode | null }
  | { kind: 'rename' | 'move' | 'delete'; folder: FolderNode }

type Options = {
  reload: () => Promise<void>
  onDone: (row: string | null, openedFolder: FolderNode | null, isNew: boolean) => void
}

export function useFolderDialogs({ reload, onDone }: Options) {
  const [dialog, setDialog] = useState<FolderDialog | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const running = useRef(false)

  const run = async (change: () => Promise<{ row: string | null; opens: FolderNode | null; isNew?: boolean }>) => {
    if (running.current) return
    running.current = true
    setBusy(true)
    setError(null)
    try {
      const { row, opens, isNew = false } = await change()
      await reload()
      setDialog(null)
      onDone(row, opens, isNew)
    } catch (err) {
      setError(errorMessage(err))
      await reload()
    } finally {
      running.current = false
      setBusy(false)
    }
  }

  return {
    dialog,
    busy,
    error,
    ask: (next: FolderDialog) => {
      setError(null)
      setDialog(next)
    },
    cancel: () => {
      if (!running.current) setDialog(null)
    },
    create: (name: string, parent: FolderNode | null) =>
      run(async () => {
        const created = await createFolder(name, parent)
        return { row: folderRow(created.id), opens: parent, isNew: true }
      }),
    rename: (folder: FolderNode, name: string) =>
      run(async () => {
        await api<Folder>(`folders/${folder.id}`, { method: 'PATCH', body: { name } })
        return { row: folderRow(folder.id), opens: null }
      }),
    move: (folder: FolderNode, parent: FolderNode | null) =>
      run(async () => {
        await moveFolder(folder, parent)
        return { row: folderRow(folder.id), opens: parent }
      }),
    remove: (folder: FolderNode) =>
      run(async () => {
        await api(`folders/${folder.id}`, { method: 'DELETE' })
        return { row: folder.parent && folderRow(folder.parent.id), opens: null }
      }),
  }
}

export type FolderDialogs = ReturnType<typeof useFolderDialogs>
