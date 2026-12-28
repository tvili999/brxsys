import { useEffect, useState } from 'react'
import { api, attachmentBlob, type Attachment, type TaskDetail } from '../api'
import { openAttachment } from '../preview'

type Page = {
  task: TaskDetail
  act: (change: () => Promise<unknown>) => Promise<boolean>
  fail: (err: unknown) => void
}

/** The task's files: attaching, opening and removing them. */
export function useFiles({ task, act, fail }: Page) {
  const [busy, setBusy] = useState(false)
  const images = task.attachments.filter((a) => a.content_type.startsWith('image/'))
  const others = task.attachments.filter((a) => !a.content_type.startsWith('image/'))

  const attach = async (files: File[]) => {
    if (!files.length) return
    setBusy(true)
    await act(async () => {
      for (const file of files) await api.upload(task.id, file)
    })
    setBusy(false)
  }
  // In the order they're shown, so ←/→ in the viewer goes through them the same way.
  const open = (file: Attachment) => void openAttachment([...images, ...others], file.id).catch(fail)
  const remove = (file: Attachment) => void act(() => api.deleteAttachment(file.id))

  return { images, others, busy, attach, open, remove }
}

/** An image's URL to show it from, once it's loaded. */
export function useImageUrl(id: number) {
  const [url, setUrl] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    attachmentBlob(id).then((blob) => live && setUrl(blob), () => {})
    return () => {
      live = false
    }
  }, [id])
  return url
}
