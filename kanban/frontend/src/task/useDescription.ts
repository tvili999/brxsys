import { useState } from 'react'
import { api } from '../api'
import type { LoadedTask } from './useTask'

/** The description's draft while it's being edited, else null. */
export function useDescription({ task, act }: LoadedTask) {
  const [draft, setDraft] = useState<string | null>(null)
  return {
    draft,
    setDraft,
    edit: () => setDraft(task.description),
    cancel: () => setDraft(null),
    save: async () => {
      if (draft !== null && (await act(() => api.updateTask(task.id, { description: draft })))) setDraft(null)
    },
  }
}
