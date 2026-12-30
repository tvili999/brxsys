import { Button, formatBytes } from '@brxsys/ui-kit'
import { Paperclip } from '@brxsys/ui-kit/icons'
import { useRef } from 'react'
import { MAX_FILE } from '../api'
import type { Row } from './row'

export function FilePicker({
  row,
  onChange,
  onError,
}: {
  row: Row
  onChange: (file: File) => void
  onError: (error: string) => void
}) {
  const input = useRef<HTMLInputElement>(null)
  const current = row.file ?? row.saved?.file
  return (
    <div className="field-input">
      <Button size="sm" icon={<Paperclip />} onClick={() => input.current?.click()}>
        {current ? 'Replace' : 'Choose file'}
      </Button>
      {current && (
        <span className="field-file">
          {current.name} <span className="field-meta">{formatBytes(current.size)}</span>
        </span>
      )}
      <input
        ref={input}
        type="file"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0]
          event.target.value = ''
          if (!file) return
          if (file.size > MAX_FILE) onError(`${file.name} is larger than 1 MB`)
          else onChange(file)
        }}
      />
    </div>
  )
}
