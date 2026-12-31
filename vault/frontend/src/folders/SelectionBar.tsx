import { Button } from '@brxsys/ui-kit'
import { FolderInput } from '@brxsys/ui-kit/icons'
import './dock.css'

type Props = { count: number; onMove: () => void; onClear: () => void }

export function SelectionBar({ count, onMove, onClear }: Props) {
  return (
    <div className="tree-dock selection-bar" role="group" aria-label="Selected secrets">
      <span className="selection-count" role="status">
        {count} selected
      </span>
      <Button size="sm" variant="ghost" onClick={onClear}>
        Clear
      </Button>
      <Button size="sm" variant="primary" icon={<FolderInput />} onClick={onMove}>
        Move to folder
      </Button>
    </div>
  )
}
