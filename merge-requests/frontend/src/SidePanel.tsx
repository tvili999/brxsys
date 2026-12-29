import type { ReactNode } from 'react'
import { Switch } from './Switch'

export type Panel = 'files' | 'comments'

/** What's in the panel beside the changes, or in its sheet. Null for the comments when there can't be any. */
export function PanelSwitch({ panel, files, comments, onPanel }: { panel: Panel; files: number; comments: number | null; onPanel: (panel: Panel) => void }) {
  if (comments === null) return null
  return (
    <Switch
      label="What the list shows"
      value={panel}
      options={[
        { value: 'files', label: `Files ${files}` },
        { value: 'comments', label: `Comments ${comments}` },
      ]}
      onChange={onPanel}
    />
  )
}

export function SidePanel({ panel, head, children }: { panel: Panel; head: ReactNode; children: ReactNode }) {
  return (
    <nav className="tree-panel" aria-label={panel === 'files' ? 'Changed files' : 'Comments'}>
      {head}
      {children}
    </nav>
  )
}
