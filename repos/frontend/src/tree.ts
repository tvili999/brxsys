import type { ChangedFile } from './contract'

export type Folder = { kind: 'folder'; name: string; path: string; children: Node[] }
/** `file` is its place in the list the tree was built from. */
export type Leaf = { kind: 'file'; name: string; file: number }
export type Node = Folder | Leaf

/** Where the file is, or was when it's gone. */
export const pathOf = (file: ChangedFile) => (file.change === 'deleted' ? file.old_path : file.new_path)

/** The part of the path up to the name, and the name. */
export function splitPath(path: string): [folder: string, name: string] {
  const at = path.lastIndexOf('/') + 1
  return [path.slice(0, at), path.slice(at)]
}

const { compare } = new Intl.Collator('en', { numeric: true })

type Building = { folders: Map<string, Building>; files: Leaf[] }

/** The files as a tree: folders first, by name. A folder with only a folder in it is one row with it. */
export function buildTree(paths: string[]): Node[] {
  const root: Building = { folders: new Map(), files: [] }
  paths.forEach((path, file) => {
    const names = path.split('/')
    const name = names.pop()!
    let at = root
    for (const folder of names) {
      let next = at.folders.get(folder)
      if (!next) at.folders.set(folder, (next = { folders: new Map(), files: [] }))
      at = next
    }
    at.files.push({ kind: 'file', name, file })
  })
  return nodesOf(root, '')
}

function nodesOf({ folders, files }: Building, parent: string): Node[] {
  const rows = [...folders].map(([first, inside]): Folder => {
    let name = first
    while (inside.files.length === 0 && inside.folders.size === 1) {
      const [[next, deeper]] = inside.folders
      name += `/${next}`
      inside = deeper
    }
    const path = `${parent}${name}`
    return { kind: 'folder', name, path, children: nodesOf(inside, `${path}/`) }
  })
  const byName = (a: Node, b: Node) => compare(a.name, b.name)
  return [...rows.sort(byName), ...files.sort(byName)]
}

/** The files' places in the order the tree shows them. */
export function treeOrder(nodes: Node[]): number[] {
  return nodes.flatMap((node) => (node.kind === 'file' ? [node.file] : treeOrder(node.children)))
}

export const plain = (text: string) => text.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase()

/** Which paths have the text in them, whatever its case and accents. */
export function filterPaths(paths: string[], filter: string): boolean[] {
  const wanted = plain(filter.trim())
  return paths.map((path) => plain(path).includes(wanted))
}
