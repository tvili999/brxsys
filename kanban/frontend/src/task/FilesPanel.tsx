import { formatBytes, IconButton } from '@brxsys/ui-kit'
import { FileText, Plus, X } from '@brxsys/ui-kit/icons'
import { useRef } from 'react'
import { Panel } from './parts'
import { useFiles, useImageUrl } from './useFiles'
import type { LoadedTask } from './useTask'

/** The task's files: images as thumbnails, others as rows. A click opens one in the file viewer. */
export function FilesPanel({ page }: { page: LoadedTask }) {
  const { images, others, busy, attach, open, remove } = useFiles(page)
  const input = useRef<HTMLInputElement>(null)
  return (
    <Panel
      title="Files"
      className="rail-panel--files"
      action={<IconButton size="sm" variant="ghost" label="Attach a file" icon={<Plus />} disabled={busy} onClick={() => input.current?.click()} />}
    >
      <input
        ref={input}
        type="file"
        multiple
        hidden
        aria-label="Attach a file"
        onChange={(event) => {
          const files = [...(event.target.files ?? [])]
          event.target.value = ''
          void attach(files)
        }}
      />
      {!images.length && !others.length && <p className="muted">Paste or drop files into the description or a comment, or attach them here.</p>}
      {images.length > 0 && (
        <div className="thumbs">
          {images.map((file) => (
            <div key={file.id} className="thumb">
              <button type="button" className="thumb-open" onClick={() => open(file)} title={file.filename}>
                <Thumb id={file.id} name={file.filename} />
                <span className="thumb-name">{file.filename}</span>
              </button>
              <IconButton size="sm" variant="ghost" label={`Remove ${file.filename}`} icon={<X />} className="row-remove" onClick={() => remove(file)} />
            </div>
          ))}
        </div>
      )}
      {others.map((file) => (
        <div key={file.id} className="file">
          <button type="button" className="file-open" onClick={() => open(file)}>
            <FileText aria-hidden />
            <span className="file-name">{file.filename}</span>
            <span className="file-size">{formatBytes(file.size)}</span>
          </button>
          <IconButton size="sm" variant="ghost" label={`Remove ${file.filename}`} icon={<X />} className="row-remove" onClick={() => remove(file)} />
        </div>
      ))}
    </Panel>
  )
}

function Thumb({ id, name }: { id: number; name: string }) {
  const url = useImageUrl(id)
  return url ? <img src={url} alt={name} /> : <span className="thumb-loading" />
}
