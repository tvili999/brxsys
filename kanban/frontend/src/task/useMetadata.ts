import { copyText } from '@brxsys/ui-kit'
import { useEffect, useState } from 'react'
import { api } from '../api'
import { nameProblem, valueProblem } from './metadata'
import type { LoadedTask } from './useTask'

/** The value in the dialog: a new one, or one the task has, whose name stays. */
type Draft = { isNew: boolean; name: string; value: string }
type Problems = { name?: string | null; value?: string | null }

/** The task's metadata, and the dialog that adds, shows, changes and removes a value. */
export function useMetadata({ task, act }: LoadedTask) {
  // Kept once the dialog is closed, as it fades with its text.
  const [draft, setDraft] = useState<Draft>({ isNew: true, name: '', value: '' })
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [problems, setProblems] = useState<Problems>({})
  /** Said for a moment on the button, as the dialog covers the toasts. */
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), 1500)
    return () => clearTimeout(timer)
  }, [copied])
  const { metadata } = task

  const show = (next: Draft) => {
    setDraft(next)
    setProblems({})
    setCopied(false)
    setOpen(true)
  }
  const change = (changes: Partial<Draft>) => {
    setDraft({ ...draft, ...changes })
    setProblems({})
  }
  const close = () => setOpen(false)

  /** Makes a change and closes the dialog, or says in it why it was refused. */
  const send = async (request: () => Promise<unknown>) => {
    setBusy(true)
    let refused: string | null = null
    await act(() => request().catch((err) => (refused = err instanceof Error ? err.message : String(err))))
    setBusy(false)
    if (refused === null) close()
    else setProblems({ value: refused })
  }

  return {
    entries: Object.entries(metadata),
    draft,
    open,
    busy,
    problems,
    copied,
    add: () => show({ isNew: true, name: '', value: '' }),
    edit: (name: string) => show({ isNew: false, name, value: metadata[name] }),
    change,
    close,
    save: async () => {
      if (busy) return
      const name = draft.name.trim()
      const wrong = { name: draft.isNew ? nameProblem(name, Object.keys(metadata)) : null, value: valueProblem(draft.value) }
      if (wrong.name || wrong.value) return setProblems(wrong)
      await send(() => api.setMetadata(task.id, name, draft.value))
    },
    remove: async () => {
      // Someone else may have removed it while the dialog was open.
      if (Object.hasOwn(metadata, draft.name)) await send(() => api.removeMetadata(task.id, draft.name))
      else close()
    },
    copy: async () => {
      if (await copyText(draft.value)) setCopied(true)
      else setProblems({ value: 'Couldn’t copy it. Select the text to copy it yourself.' })
    },
  }
}

export type MetadataEditor = ReturnType<typeof useMetadata>
