import { useState } from 'react'
import { api } from '../api'
import type { LoadedTask } from './useTask'

/** The comment being written, and the one being edited. */
export function useComments({ task, act }: LoadedTask) {
  const [draft, setDraft] = useState('')
  const [editing, setEditing] = useState<{ id: number; body: string } | null>(null)
  return {
    draft,
    setDraft,
    send: async () => {
      if (draft.trim() && (await act(() => api.comment(task.id, draft)))) setDraft('')
    },
    editing,
    setEditing,
    saveEdit: async () => {
      if (editing && (await act(() => api.updateComment(editing.id, editing.body)))) setEditing(null)
    },
    remove: (id: number) => void act(() => api.deleteComment(id)),
  }
}

export type Comments = ReturnType<typeof useComments>
