import { Input } from '@brxsys/ui-kit'
import { ChevronDown, ChevronRight, FileText, FolderClosed, FolderOpen, MessageSquare, Search } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, type CSSProperties } from 'react'
import { ChangePill } from './ChangePill'
import type { Item } from './files'
import type { FileTalk } from './grouped'
import { LineCounts } from './LineCounts'
import type { Folder, Leaf, Node } from './tree'
import type { FilesView } from './useFiles'
import { useTree, type TreeView } from './useTree'

/** What's said in each file. */
type Talks = (FileTalk | null)[]

/** The changed files as a tree with a filter, with the file being read marked. */
export function FileTree({ view, talks, onPick }: { view: FilesView; talks: Talks; onPick: (at: number) => void }) {
  const { items, reading } = view
  const tree = useTree(items, view.tree)
  const rows = useRef<HTMLDivElement>(null)

  // The mark stays in sight. Only the tree scrolls for it, not the page.
  useEffect(() => {
    const box = rows.current
    const marked = box?.querySelector('[aria-current]')
    if (!box || !marked) return
    const at = marked.getBoundingClientRect()
    const { top, bottom } = box.getBoundingClientRect()
    if (at.top < top) box.scrollTop -= top - at.top + at.height
    else if (at.bottom > bottom) box.scrollTop += at.bottom - bottom + at.height
  }, [reading])

  return (
    <div className="tree">
      <Input
        shellClassName="tree-filter"
        icon={<Search />}
        type="search"
        placeholder="Filter files"
        aria-label="Filter files"
        value={tree.filter}
        onChange={(event) => tree.setFilter(event.target.value)}
      />
      <div ref={rows} className="tree-rows">
        {tree.nodes.length > 0 ? (
          <Rows nodes={tree.nodes} depth={0} items={items} talks={talks} reading={reading} tree={tree} onPick={onPick} />
        ) : (
          <p className="tree-none">No file has that in its name.</p>
        )}
      </div>
    </div>
  )
}

type RowsProps = { nodes: Node[]; depth: number; items: Item[]; talks: Talks; reading: number; tree: TreeView; onPick: (at: number) => void }

export function Rows({ nodes, ...rest }: RowsProps) {
  return (
    <ul>
      {nodes.map((node) =>
        node.kind === 'folder' ? <FolderRow key={`${node.path}/`} folder={node} {...rest} /> : <FileRow key={node.file} leaf={node} {...rest} />,
      )}
    </ul>
  )
}

const indent = (depth: number) => ({ '--depth': depth }) as CSSProperties

function FolderRow({ folder, depth, tree, ...rest }: Omit<RowsProps, 'nodes'> & { folder: Folder }) {
  const closed = tree.isClosed(folder.path)
  return (
    <li>
      <button
        type="button"
        className="tree-row tree-row--folder"
        style={indent(depth)}
        aria-expanded={!closed}
        title={folder.path}
        onClick={() => tree.toggle(folder.path)}
      >
        {closed ? <ChevronRight className="tree-chevron" aria-hidden /> : <ChevronDown className="tree-chevron" aria-hidden />}
        {closed ? <FolderClosed aria-hidden /> : <FolderOpen aria-hidden />}
        <span className="tree-name">{folder.name}</span>
      </button>
      {!closed && <Rows nodes={folder.children} depth={depth + 1} tree={tree} {...rest} />}
    </li>
  )
}

function FileRow({ leaf, depth, items, talks, reading, onPick }: Omit<RowsProps, 'nodes'> & { leaf: Leaf }) {
  const { file, path } = items[leaf.file]
  const open = talks[leaf.file]?.open ?? 0
  return (
    <li>
      <button
        type="button"
        className={`tree-row tree-row--${file.change}`}
        style={indent(depth)}
        aria-current={leaf.file === reading ? 'location' : undefined}
        title={path}
        onClick={() => onPick(leaf.file)}
      >
        <FileText aria-hidden />
        <span className="tree-name">{leaf.name}</span>
        <ChangePill change={file.change} />
        {open > 0 && (
          <span className="tree-talk">
            <MessageSquare aria-hidden />
            {open}
            <span className="bx-visually-hidden"> open {open === 1 ? 'discussion' : 'discussions'}</span>
          </span>
        )}
        <LineCounts added={file.added} removed={file.removed} />
      </button>
    </li>
  )
}
