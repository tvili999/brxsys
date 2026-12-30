import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api, errorMessage, type Entry, type Folder, type TemporaryEntry } from './api'
import { useOpenFolders } from './folders/openFolders'
import { buildTree } from './folders/tree'

const REFRESH_EVERY = 30_000

type View =
  | { kind: 'list' }
  | { kind: 'entry'; id: string }
  | { kind: 'edit'; id: string | null; folder: number | null }

const LIST: View = { kind: 'list' }

export function useVault() {
  const [entries, setEntries] = useState<Entry[] | null>(null)
  const [folders, setFolders] = useState<Folder[]>([])
  const [temporary, setTemporary] = useState<TemporaryEntry[]>([])
  const [now, setNow] = useState(() => Date.now())
  const [error, setError] = useState<string | null>(null)
  const [view, setView] = useState<View>(LIST)
  const newestLoad = useRef(0)
  const openFolders = useOpenFolders()

  const load = useCallback(() => {
    const number = ++newestLoad.current
    const loading = Promise.all([
      api<Entry[]>('entries'),
      api<Folder[]>('folders'),
      api<TemporaryEntry[]>('temporary'),
    ])
    return loading.then(
      ([entries, folders, temporary]) => {
        if (number !== newestLoad.current) return
        setEntries(entries)
        setFolders(folders)
        setTemporary(temporary)
        setNow(Date.now())
        setError(null)
      },
      (err: unknown) => setError(errorMessage(err)),
    )
  }, [])
  useEffect(() => void load(), [load])

  useEffect(() => {
    const timer = window.setInterval(() => {
      setNow(Date.now())
      api<TemporaryEntry[]>('temporary').then(setTemporary, () => {})
    }, REFRESH_EVERY)
    return () => window.clearInterval(timer)
  }, [])

  const tree = useMemo(() => buildTree(folders, entries ?? []), [folders, entries])

  return {
    entries,
    tree,
    openFolders,
    temporary: temporary.filter((entry) => new Date(entry.expires_at).getTime() > now),
    now,
    error,
    load,
    view,
    entry: view.kind !== 'list' && view.id ? entries?.find((entry) => entry.id === view.id) : undefined,
    showList: () => setView(LIST),
    showEntry: (id: string) => setView({ kind: 'entry', id }),
    editEntry: (id: string) => setView({ kind: 'edit', id, folder: null }),
    newEntry: (folder: number | null) => setView({ kind: 'edit', id: null, folder }),
    saved: (saved: Entry, previous: Entry | undefined) => {
      setEntries((entries) => [...(entries ?? []).filter(({ id }) => id !== saved.id), saved])
      void load()
      if (saved.folder_id !== (previous?.folder_id ?? null)) {
        openFolders.reveal(tree.byId.get(saved.folder_id ?? 0) ?? null, tree)
      }
      setView({ kind: 'entry', id: saved.id })
    },
    deleted: (deleted: Entry) => {
      setEntries((entries) => entries?.filter(({ id }) => id !== deleted.id) ?? null)
      void load()
      setView(LIST)
    },
    temporaryGone: (entry: TemporaryEntry) => {
      setTemporary((entries) => entries.filter(({ id }) => id !== entry.id))
      void load()
    },
  }
}

export type Vault = ReturnType<typeof useVault>
