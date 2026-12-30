import type { Entry, Folder } from '../api'

export type FolderNode = {
  id: number
  name: string
  path: string
  parent: FolderNode | null
  folders: FolderNode[]
  entries: Entry[]
  secretCount: number
}

export type Tree = {
  folders: FolderNode[]
  entries: Entry[]
  byId: Map<number, FolderNode>
}

export type FolderChoice = { folder: FolderNode; depth: number }

const names = new Intl.Collator(undefined, { numeric: true })
const byName = (a: FolderNode, b: FolderNode) => names.compare(a.name, b.name) || a.id - b.id

export function buildTree(folders: Folder[], entries: Entry[]): Tree {
  const byId = new Map<number, FolderNode>(
    folders.map(({ id, name }) => [
      id,
      { id, name, path: name, parent: null, folders: [], entries: [], secretCount: 0 },
    ]),
  )
  const tree: Tree = { folders: [], entries: [], byId }

  for (const { id, parent_id } of folders) {
    const node = byId.get(id)!
    node.parent = parentOf(byId, parent_id)
    const siblings = node.parent?.folders ?? tree.folders
    siblings.push(node)
  }
  for (const entry of entries) {
    const holder = parentOf(byId, entry.folder_id) ?? tree
    holder.entries.push(entry)
  }
  tree.folders.sort(byName).forEach(finish)
  return tree
}

function parentOf(byId: Map<number, FolderNode>, id: number | null) {
  return id === null ? null : (byId.get(id) ?? null)
}

function finish(node: FolderNode) {
  if (node.parent) node.path = `${node.parent.path}/${node.name}`
  node.folders.sort(byName).forEach(finish)
  node.secretCount = node.folders.reduce((sum, child) => sum + child.secretCount, node.entries.length)
}

export function folderChoices(tree: Tree): FolderChoice[] {
  const choicesIn = (folders: FolderNode[], depth: number): FolderChoice[] =>
    folders.flatMap((folder) => [{ folder, depth }, ...choicesIn(folder.folders, depth + 1)])
  return choicesIn(tree.folders, 0)
}

export function withAncestors(folder: FolderNode | null): FolderNode[] {
  return folder ? [folder, ...withAncestors(folder.parent)] : []
}

export function canMoveInto(folder: FolderNode, target: FolderNode | null): boolean {
  return folder.parent !== target && !withAncestors(target).includes(folder)
}
