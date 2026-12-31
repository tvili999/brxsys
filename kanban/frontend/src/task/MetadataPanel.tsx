import { IconButton } from '@brxsys/ui-kit'
import { ExternalLink, Pencil, Plus } from '@brxsys/ui-kit/icons'
import { useEffect, useRef } from 'react'
import { isAddress, shortAddress } from './metadata'
import { MetadataDialog } from './MetadataDialog'
import { Panel } from './parts'
import { useMetadata } from './useMetadata'
import type { LoadedTask } from './useTask'

/** Values under names that people, sessions and other packages attached to the task. */
export function MetadataPanel({ page }: { page: LoadedTask }) {
  const editor = useMetadata(page)
  const { entries, open } = editor
  const add = useRef<HTMLButtonElement>(null)
  // The dialog gives the focus back to the button that opened it, which goes with a removed value.
  const wasOpen = useRef(false)
  useEffect(() => {
    if (wasOpen.current && !open && document.activeElement === document.body) add.current?.focus()
    wasOpen.current = open
  }, [open])

  return (
    <Panel
      title="Metadata"
      className="rail-panel--metadata"
      action={<IconButton ref={add} size="sm" variant="ghost" label="Add metadata" icon={<Plus />} onClick={editor.add} />}
    >
      {entries.length === 0 && <p className="muted">Values under names, such as a branch or an address.</p>}
      {entries.length > 0 && (
        <ul className="metadata">
          {entries.map(([name, value]) => (
            <li key={name} className="metadata-row">
              <span className="metadata-name" title={name}>
                {name}
              </span>
              <IconButton size="sm" variant="ghost" label={`Edit ${name}`} icon={<Pencil />} className="metadata-edit" onClick={() => editor.edit(name)} />
              <Value value={value} />
            </li>
          ))}
        </ul>
      )}
      <MetadataDialog editor={editor} />
    </Panel>
  )
}

function Value({ value }: { value: string }) {
  if (!isAddress(value))
    return (
      <span className="metadata-value" title={value}>
        {value}
      </span>
    )
  return (
    <a className="metadata-value metadata-link" href={value} target="_blank" rel="noreferrer" title={value}>
      <span className="metadata-address">
        <bdi dir="ltr">{shortAddress(value)}</bdi>
      </span>
      <ExternalLink aria-hidden />
    </a>
  )
}
