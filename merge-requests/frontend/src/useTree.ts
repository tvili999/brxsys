import { useMemo, useState } from 'react'
import type { Item } from './files'
import { buildTree, filterPaths, type Node } from './tree'

/** The tree of the files: its filter, and which folders are closed. */
export function useTree(items: Item[], whole: Node[]) {
  const [filter, setFilter] = useState('')
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set())
  const filtered = filter.trim() !== ''

  const nodes = useMemo(() => {
    if (!filtered) return whole
    const paths = items.map((item) => item.path)
    const found = filterPaths(paths, filter).flatMap((fits, at) => (fits ? [at] : []))
    return withPlaces(buildTree(found.map((at) => paths[at])), found)
  }, [items, whole, filter, filtered])

  return {
    nodes,
    filter,
    setFilter,
    /** What the filter finds is never hidden in a closed folder. */
    isClosed: (path: string) => !filtered && closed.has(path),
    toggle(path: string) {
      const next = new Set(closed)
      if (!next.delete(path)) next.add(path)
      setClosed(next)
    },
  }
}

export type TreeView = ReturnType<typeof useTree>

/** The tree with the files' places in the whole list, instead of among those found. */
function withPlaces(nodes: Node[], places: number[]): Node[] {
  return nodes.map((node) =>
    node.kind === 'file' ? { ...node, file: places[node.file] } : { ...node, children: withPlaces(node.children, places) },
  )
}
