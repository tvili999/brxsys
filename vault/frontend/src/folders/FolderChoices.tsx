import { Folder, House } from '@brxsys/ui-kit/icons'
import type { CSSProperties } from 'react'
import { folderChoices, type FolderNode, type Tree } from './tree'

type Props = {
  tree: Tree
  topLabel: string
  canPick: (folder: FolderNode | null) => boolean
  onPick: (folder: FolderNode | null) => void
}

export function FolderChoices({ tree, topLabel, canPick, onPick }: Props) {
  return (
    <ul className="folder-choices" aria-label="Where to">
      {[{ folder: null, depth: 0 }, ...folderChoices(tree)].map(({ folder, depth }) => (
        <li key={folder?.id ?? 'top'}>
          <button
            type="button"
            className="folder-choice"
            style={{ '--depth': depth } as CSSProperties}
            title={folder?.path}
            disabled={!canPick(folder)}
            onClick={() => onPick(folder)}
          >
            {folder ? <Folder aria-hidden /> : <House aria-hidden />}
            <span className="folder-choice-name">{folder?.name ?? topLabel}</span>
          </button>
        </li>
      ))}
    </ul>
  )
}
