import { useState } from 'react'
import { api, type TaskRef } from '../api'
import type { LoadedTask } from './useTask'

/** What a task is being picked for. */
export type Picking = 'parent' | 'dependency' | 'subtask'

/**
 * The task's links to others: its parent, subtasks and dependencies. Shared by the sections that
 * show them, as only one picker is open at a time.
 */
export function useLinks({ task, act }: LoadedTask) {
  const [picking, setPicking] = useState<Picking | null>(null)
  const [newSubtask, setNewSubtask] = useState('')

  return {
    picking,
    pick: (what: Picking) => setPicking(what),
    cancelPicking: () => setPicking(null),
    /** Links the picked task as what it was picked for. */
    link: (picked: TaskRef) => {
      setPicking(null)
      if (picking === 'parent') void act(() => api.updateTask(task.id, { parent_id: picked.id }))
      else if (picking === 'subtask') void act(() => api.updateTask(picked.id, { parent_id: task.id }))
      else if (picking === 'dependency') void act(() => api.addDependency(task.id, picked.id))
    },
    detachParent: () => void act(() => api.updateTask(task.id, { parent_id: null })),
    detachSubtask: (id: number) => void act(() => api.updateTask(id, { parent_id: null })),
    removeDependency: (id: number) => void act(() => api.removeDependency(task.id, id)),
    newSubtask,
    setNewSubtask,
    createSubtask: async () => {
      const title = newSubtask.trim()
      if (title && (await act(() => api.createTask({ board_id: task.board_id, title, parent_id: task.id })))) setNewSubtask('')
    },
  }
}

export type Links = ReturnType<typeof useLinks>
