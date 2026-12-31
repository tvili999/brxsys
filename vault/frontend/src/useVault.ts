import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api, errorMessage, type Entry, type Folder, type TemporaryEntry } from './api'
import { useOpenFolders } from './folders/openFolders'
import { secretRow } from './folders/rows'
import { buildTree } from './folders/tree'
import { useSearch } from './folders/useSearch'
import { useSelection } from './folders/useSelection'

const REFRESH_EVERY = 30_000

type View =
  | { kind: 'list' }
  | { kind: 'entry'; id: string }
  | { kind: 'edit'; id: string | null; folder: number | null }

export type ListPlace = { scroll: number; row: string | null }

const LIST: View = { kind: 'list' }

export function useVault() {
  const [entries, setEntries] = useState<Entry[] | null>(null)
  const [folders, setFolders] = useState<Folder[]>([])
  const [temporary, setTemporary] = useState<TemporaryEntry[]>([])
  const [now, setNow] = useState(() => Date.now())
  const [error, setError] = useState<string | null>(null)
  const [view, setView] = useState<View>(LIST)
  const [place, setPlace] = useState<ListPlace | null>(null)
  const newestLoad = useRef(0)
  const openFolders = useOpenFolders()

  const reload = useCallback(() => {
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
        return entries
      },
      (err: unknown) => {
        setError(errorMessage(err))
      },
    )
  }, [])
  const load = useCallback(() => reload().then(() => {}), [reload])
  useEffect(() => void load(), [load])

  useEffect(() => {
    const timer = window.setInterval(() => {
      setNow(Date.now())
      api<TemporaryEntry[]>('temporary').then(setTemporary, () => {})
    }, REFRESH_EVERY)
    return () => window.clearInterval(timer)
  }, [])

  const tree = useMemo(() => buildTree(folders, entries ?? []), [folders, entries])
  const search = useSearch(folders, entries, tree)
  const selection = useSelection(entries)

  const show = (next: View, row: string | null = null) => {
    if (view.kind === 'list') setPlace({ scroll: window.scrollY, row })
    setView(next)
    if (next.kind !== 'list') window.scrollTo(0, 0)
  }

  return {
    entries,
    tree,
    openFolders,
    search,
    selection,
    temporary: temporary.filter((entry) => new Date(entry.expires_at).getTime() > now),
    now,
    error,
    load,
    view,
    place,
    entry: view.kind !== 'list' && view.id ? entries?.find((entry) => entry.id === view.id) : undefined,
    showList: () => show(LIST),
    showEntry: (id: string) => show({ kind: 'entry', id }, secretRow(id)),
    editEntry: (id: string) => show({ kind: 'edit', id, folder: null }),
    newEntry: (folder: number | null) => show({ kind: 'edit', id: null, folder }),
    saved: (saved: Entry, previous: Entry | undefined) => {
      setEntries((entries) => [...(entries ?? []).filter(({ id }) => id !== saved.id), saved])
      void load()
      if (!previous) setPlace((place) => ({ scroll: place?.scroll ?? 0, row: secretRow(saved.id) }))
      if (saved.folder_id !== (previous?.folder_id ?? null)) {
        openFolders.reveal(tree.byId.get(saved.folder_id ?? 0) ?? null, tree)
      }
      show({ kind: 'entry', id: saved.id })
    },
    deleted: (deleted: Entry) => {
      setEntries((entries) => entries?.filter(({ id }) => id !== deleted.id) ?? null)
      void load()
      show(LIST)
    },
    /** After something of it wasn't found: that can also be only a field, which is gone from `entries` then. */
    leaveIfGone: async (entry: Entry): Promise<boolean> => {
      const current = await reload()
      if (!current || current.some(({ id }) => id === entry.id)) return false
      setView((view) => (view.kind === 'entry' && view.id === entry.id ? LIST : view))
      return true
    },
    temporaryGone: (entry: TemporaryEntry) => {
      setTemporary((entries) => entries.filter(({ id }) => id !== entry.id))
      void load()
    },
  }
}

export type Vault = ReturnType<typeof useVault>
