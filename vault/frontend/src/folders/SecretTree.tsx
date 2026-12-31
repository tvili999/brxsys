import { Checkbox, cx } from '@brxsys/ui-kit'
import { ChevronRight, Folder, FolderOpen, KeyRound } from '@brxsys/ui-kit/icons'
import type { CSSProperties, ReactNode, Ref } from 'react'
import type { Entry } from '../api'
import { ScopePill } from '../ScopePill'
import { folderRow, moveWithKey, secretRow } from './rows'
import type { FolderNode, Tree } from './tree'
import type { Drag } from './useDrag'
import './tree.css'

type Actions = {
  isOpen: (folder: FolderNode) => boolean
  onToggle: (folder: FolderNode) => void
  onOpenSecret: (entry: Entry) => void
  isSelected: (entry: Entry) => boolean
  onSelect: (entry: Entry) => void
  folderMenu: (folder: FolderNode) => ReactNode
  drag: Drag
}

const indented = (depth: number) => ({ '--depth': depth }) as CSSProperties

export function SecretTree({ tree, ref, ...actions }: { tree: Tree; ref: Ref<HTMLUListElement> } & Actions) {
  return (
    <ul
      ref={ref}
      className="secret-tree"
      aria-label="Secrets"
      onKeyDown={(event) => {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return
        if (moveWithKey(event.currentTarget, event.key)) event.preventDefault()
      }}
    >
      <Level folders={tree.folders} entries={tree.entries} depth={0} {...actions} />
    </ul>
  )
}

function Level({
  folders,
  entries,
  depth,
  ...actions
}: { folders: FolderNode[]; entries: Entry[]; depth: number } & Actions) {
  return (
    <>
      {folders.map((folder) => (
        <FolderItem key={folderRow(folder.id)} folder={folder} depth={depth} {...actions} />
      ))}
      {entries.map((entry) => (
        <SecretItem key={secretRow(entry.id)} entry={entry} depth={depth} {...actions} />
      ))}
    </>
  )
}

function FolderItem({ folder, depth, ...actions }: { folder: FolderNode; depth: number } & Actions) {
  const open = actions.isOpen(folder)
  const isEmpty = folder.folders.length + folder.entries.length === 0
  return (
    <li>
      <div
        className={cx(
          'tree-row',
          actions.drag.isDragged(folder) && 'tree-row--dragged',
          actions.drag.isOver(folder) && 'tree-row--drop',
        )}
        style={indented(depth)}
        {...actions.drag.folderSource(folder)}
        {...actions.drag.target(folder)}
      >
        <button
          type="button"
          className="tree-button tree-folder"
          data-tree-row={folderRow(folder.id)}
          aria-expanded={open}
          title={folder.path}
          onClick={() => actions.onToggle(folder)}
        >
          <span className="tree-name">
            <ChevronRight className={cx('tree-chevron', open && 'tree-chevron--open')} aria-hidden />
            {open ? <FolderOpen aria-hidden /> : <Folder aria-hidden />}
            <span className="tree-text">{folder.name}</span>
          </span>
          <span className="tree-count">
            {folder.secretCount}
            <span className="tree-count-unit">{folder.secretCount === 1 ? ' secret' : ' secrets'}</span>
          </span>
        </button>
        {actions.folderMenu(folder)}
      </div>
      {open && (
        <ul>
          {isEmpty ? (
            <li className="tree-empty" style={indented(depth + 1)}>
              Empty
            </li>
          ) : (
            <Level folders={folder.folders} entries={folder.entries} depth={depth + 1} {...actions} />
          )}
        </ul>
      )}
    </li>
  )
}

function SecretItem({ entry, depth, ...actions }: { entry: Entry; depth: number } & Actions) {
  const selected = actions.isSelected(entry)
  return (
    <li>
      <div
        className={cx(
          'tree-row',
          selected && 'tree-row--selected',
          actions.drag.isDragged(entry) && 'tree-row--dragged',
        )}
        style={indented(depth)}
        {...actions.drag.secretSource(entry)}
      >
        <Checkbox
          className="tree-check"
          aria-label={`Select ${entry.name}`}
          data-tree-check
          checked={selected}
          onChange={() => actions.onSelect(entry)}
        />
        <button
          type="button"
          className={cx('tree-button tree-secret', entry.overridden && 'tree-secret--overridden')}
          data-tree-row={secretRow(entry.id)}
          onClick={() => actions.onOpenSecret(entry)}
        >
          <span className="tree-name">
            <span className="tree-chevron" />
            <KeyRound aria-hidden />
            <span className="tree-text bx-mono">{entry.name}</span>
          </span>
          <span className="tree-description">{entry.description}</span>
          <span className="tree-fields">{entry.fields.map((field) => field.name).join(', ')}</span>
          <span className="tree-scope">
            <ScopePill entry={entry} />
          </span>
        </button>
      </div>
    </li>
  )
}
