import { cx, formatBytes, IconButton } from '@brxsys/ui-kit'
import { Image as ImageIcon, LoaderCircle, Paperclip } from '@brxsys/ui-kit/icons'
import { useContext, useRef, useState, type RefObject } from 'react'
import { upload } from './api'
import { fileHref, linkedPage, linkText, pageHash } from './links'
import { Wiki } from './wiki'

type Props = {
  value: string
  onChange: (value: string) => void
  onError: (message: string) => void
  /** Ctrl/Cmd+Enter. */
  onDone: () => void
  area: RefObject<HTMLTextAreaElement | null>
}

type Upload = { key: number; name: string; size: number; done: number }

let nextUpload = 0

/**
 * The page's Markdown as plain text. Images and files pasted, dropped or picked are uploaded, with
 * their progress shown, and linked where the cursor was: images inline, others as links. A pasted
 * link of a page gets its title.
 */
export function Editor({ value, onChange, onError, onDone, area }: Props) {
  const { tree } = useContext(Wiki)
  const [uploads, setUploads] = useState<Upload[]>([])
  const [dragOver, setDragOver] = useState(false)
  const images = useRef<HTMLInputElement>(null)
  const files = useRef<HTMLInputElement>(null)
  // The latest text, for inserting after an upload that finished while the user kept typing.
  const latest = useRef(value)
  latest.current = value

  const add = async (picked: File[]) => {
    if (!picked.length) return
    const links = await Promise.all(
      picked.map(async (file) => {
        const key = nextUpload++
        setUploads((current) => [...current, { key, name: file.name || 'pasted image', size: file.size, done: 0 }])
        try {
          const stored = await upload(file, (done) =>
            setUploads((current) => current.map((u) => (u.key === key ? { ...u, done } : u))),
          )
          const link = `[${linkText(stored.filename)}](${fileHref(stored.id)})`
          return file.type.startsWith('image/') ? `!${link}` : link
        } catch (err) {
          onError(err instanceof Error ? err.message : String(err))
          return null
        } finally {
          setUploads((current) => current.filter((u) => u.key !== key))
        }
      }),
    )
    const added = links.filter((link) => link !== null)
    if (!added.length) return
    const text = latest.current
    const at = Math.min(area.current?.selectionStart ?? text.length, text.length)
    const before = text.slice(0, at)
    const gap = before && !before.endsWith('\n') ? '\n' : ''
    onChange(`${before}${gap}${added.join('\n')}\n${text.slice(at)}`)
  }

  return (
    <div className={cx('wk-editor', dragOver && 'wk-editor--drop')}>
      <textarea
        ref={area}
        value={value}
        rows={12}
        placeholder="Write in Markdown…"
        aria-label="Content, in Markdown"
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
            event.preventDefault()
            onDone()
          }
        }}
        onPaste={(event) => {
          const pasted = [...event.clipboardData.files]
          if (pasted.length) {
            event.preventDefault()
            void add(pasted)
            return
          }
          const page = linkedPage(event.clipboardData.getData('text/plain').trim())
          const title = tree?.get(page)?.title
          const { selectionStart: start, selectionEnd: end } = event.currentTarget
          // Over selected text, or as a link's target, it's pasted as it is.
          if (page === null || !title || start !== end || value.slice(0, start).endsWith('](')) return
          event.preventDefault()
          // As typed, so undo takes it back.
          document.execCommand('insertText', false, `[${linkText(title)}](${pageHash(page)})`)
        }}
        onDragOver={(event) => {
          if (event.dataTransfer.types.includes('Files')) {
            event.preventDefault()
            setDragOver(true)
          }
        }}
        onDragLeave={() => setDragOver(false)}
        onDrop={(event) => {
          setDragOver(false)
          const dropped = [...event.dataTransfer.files]
          if (dropped.length) {
            event.preventDefault()
            void add(dropped)
          }
        }}
      />
      {uploads.map((u) => (
        <div key={u.key} className="wk-upload" role="status">
          <LoaderCircle aria-hidden />
          <span>
            Uploading {u.name} · {formatBytes(u.size)}
          </span>
          <progress value={u.done} aria-label={`Upload of ${u.name}`} />
        </div>
      ))}
      <div className="wk-editor-footer">
        <IconButton size="sm" variant="ghost" label="Add images" icon={<ImageIcon />} onClick={() => images.current?.click()} />
        <IconButton size="sm" variant="ghost" label="Attach files" icon={<Paperclip />} onClick={() => files.current?.click()} />
        <span>Paste or drop images and files</span>
        {[images, files].map((ref, index) => (
          <input
            key={index}
            ref={ref}
            type="file"
            multiple
            hidden
            accept={index === 0 ? 'image/*' : undefined}
            onChange={(event) => {
              void add([...(event.target.files ?? [])])
              event.target.value = ''
            }}
          />
        ))}
      </div>
    </div>
  )
}
