import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { CommitLog } from './commitLog'
import { stepFrom, whatIsShown, type Shown, type Step } from './commits'
import type { At } from './discussions'

const ALL_CHANGES: Shown = { kind: 'all' }

type Asked = { at: At; version: string; picked: string | null; onPick: (commit: string | null) => void }

export function useCommits({ at, version, picked, onPick }: Asked) {
  const has = at.provider.commits
  const log = useMemo(() => new CommitLog(at), [at])
  const { oldestFirst, problem, files } = useSyncExternalStore(log.subscribe, log.snapshot)
  const [isOpen, setOpen] = useState(false)

  useEffect(() => {
    if (has) void log.load(version)
  }, [has, log, version])
  useEffect(() => {
    if (has && picked !== null) void log.openFiles(picked)
  }, [has, log, picked])
  useEffect(() => (has && isOpen ? log.openList() : undefined), [has, log, isOpen])

  const shown = has ? whatIsShown(picked, oldestFirst, problem !== null) : ALL_CHANGES
  const open = useCallback(() => setOpen(true), [])
  const close = useCallback(() => setOpen(false), [])
  return {
    has,
    oldestFirst,
    problem,
    shown,
    files: shown.kind === 'commit' ? (files.get(shown.commit.id) ?? null) : null,
    isOpen,
    open,
    close,
    pick: onPick,
    step: (by: 1 | -1): Step | null => stepFrom(shown, oldestFirst, by),
    loadAgain: () => void log.load(version),
    openFilesAgain: () => void (picked !== null && log.openFiles(picked)),
  }
}

export type CommitsView = ReturnType<typeof useCommits>
