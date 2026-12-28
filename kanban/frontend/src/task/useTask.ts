import { useToast } from '@brxsys/ui-kit'
import { useEffect, useRef, useState } from 'react'
import { api, type Column, type Run, type TaskDetail } from '../api'
import { NO_EVENTS, withLatest, withOlder } from './eventPages'

type Options = {
  taskId: number
  /** Bumped when something may have changed the task, to reload. */
  version: number
  /** The task is on this board: the page may show another one's. */
  onBoard: (board: number, task: number) => void
}

/**
 * The task page's outer viewmodel: the task with its events and runs, the title being edited, and
 * the changes that concern the whole task. The sections' own viewmodels build on it.
 */
export function useTask({ taskId, version, onBoard }: Options) {
  const toast = useToast()
  const [task, setTask] = useState<TaskDetail | null>(null)
  const [columns, setColumns] = useState<Column[]>([])
  const [history, setHistory] = useState(NO_EVENTS)
  const [runs, setRuns] = useState<Run[]>([])
  const [title, setTitle] = useState('')
  const titleFocused = useRef(false)
  const shown = useRef(taskId)
  shown.current = taskId
  // Loads are numbered: a run's events come in bursts, and a slow, older answer mustn't undo a newer one.
  const loads = useRef(0)
  const newest = useRef(0)

  const fail = (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })

  // Another task opened: start fresh. Without a task the sections go, and their drafts with them.
  useEffect(() => {
    setTask(null)
    setHistory(NO_EVENTS)
    titleFocused.current = false
  }, [taskId])

  const load = async () => {
    const number = ++loads.current
    const [loaded, latest, taskRuns] = await Promise.all([api.task(taskId), api.taskEvents(taskId), api.runs(taskId)])
    // Another task was opened meanwhile: this one mustn't take its place.
    if (shown.current !== taskId || number < newest.current) return loaded
    newest.current = number
    setTask(loaded)
    setHistory((held) => withLatest(held, latest))
    setRuns(taskRuns)
    if (!titleFocused.current) setTitle(loaded.title)
    return loaded
  }

  useEffect(() => {
    let live = true
    load().then(
      (loaded) => live && onBoard(loaded.board_id, loaded.id),
      (err) => live && fail(err),
    )
    return () => {
      live = false
    }
  }, [taskId, version]) // eslint-disable-line react-hooks/exhaustive-deps

  const boardId = task?.board_id
  useEffect(() => {
    if (boardId === undefined) return
    let live = true
    api.board(boardId).then((view) => live && setColumns(view.columns), fail)
    return () => {
      live = false
    }
  }, [boardId, version]) // eslint-disable-line react-hooks/exhaustive-deps

  /** Loads the events before the oldest one held; says whether it worked. */
  const loadOlder = async () => {
    const before = history.events.at(-1)?.id
    if (before === undefined) return false
    try {
      const older = await api.taskEvents(taskId, before)
      if (shown.current !== taskId) return false
      setHistory((held) => withOlder(held, older, before))
      return true
    } catch (err) {
      fail(err)
      return false
    }
  }

  /** Runs a change, then reloads the task. Says whether it worked; an error is shown. */
  const act = async (change: () => Promise<unknown>) => {
    try {
      await change()
      await load()
      return true
    } catch (err) {
      fail(err)
      return false
    }
  }

  /** While the title has focus, a reload leaves it as it's being written. */
  const startTitle = () => {
    titleFocused.current = true
  }
  const saveTitle = () => {
    titleFocused.current = false
    if (!task) return
    const next = title.trim().replace(/\s+/g, ' ')
    if (!next) setTitle(task.title)
    else if (next !== task.title) void act(() => api.updateTask(taskId, { title: next }))
  }
  const resetTitle = () => {
    titleFocused.current = false
    if (task) setTitle(task.title)
  }

  /** Deletes the task; says whether it worked. */
  const remove = async () => {
    try {
      await api.deleteTask(taskId)
      toast({ tone: 'green', message: `Deleted #${taskId} “${task?.title}”` })
      return true
    } catch (err) {
      fail(err)
      return false
    }
  }

  return {
    task,
    columns,
    /** What happened to the task, newest first, as far back as it was asked for. */
    history,
    loadOlder,
    runs,
    title,
    setTitle,
    startTitle,
    saveTitle,
    resetTitle,
    act,
    fail,
    /** To the end of a column, of its board or another. */
    moveTo: (column: number) => act(() => api.moveTask(taskId, column, Number.MAX_SAFE_INTEGER)),
    setType: (type: number) => act(() => api.updateTask(taskId, { type_id: type })),
    clearFlag: () => act(() => api.clearFlag(taskId)),
    /** Starts the automation of the column the task is in again. */
    runAgain: () => act(() => api.runAgain(taskId)),
    stopRun: (run: number) => act(() => api.stopRun(run)),
    remove,
  }
}

/** The outer viewmodel once its task is loaded, as the sections get it. */
export type LoadedTask = ReturnType<typeof useTask> & { task: TaskDetail }
