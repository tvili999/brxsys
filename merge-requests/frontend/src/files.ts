import type { ChangedFile } from './contract'
import { columns, pairLines, parseDiff, type Line, type Pair } from './diff'
import { buildTree, pathOf, treeOrder, type Node } from './tree'

/** A changed file, ready to be shown. */
export type Item = {
  /** Names it, also in a later version of the changes. */
  id: string
  path: string
  file: ChangedFile
  lines: Line[]
  pairs: Pair[]
  /** The columns of its longest line, on both sides and on each. */
  width: { all: number; left: number; right: number }
  startsFolded: boolean
}

/** The id of the element that shows the file. */
export const elementId = (id: string) => `file:${id}`

/** A file with more lines than this starts folded. */
export const LONG_FILE = 1000

/** The files in the order of the tree, and the tree with their places in that order. */
export function prepareFiles(files: ChangedFile[]): { items: Item[]; tree: Node[] } {
  const sorted = treeOrder(buildTree(files.map(pathOf))).map((at) => files[at])
  const seen = new Map<string, number>()
  const items = sorted.map((file) => {
    const path = pathOf(file)
    // The same path can be there twice, e.g. a file that a folder link replaced.
    const times = seen.get(path) ?? 0
    seen.set(path, times + 1)
    return prepareFile(file, path, times ? `${path}\0${times}` : path)
  })
  return { items, tree: buildTree(items.map((item) => item.path)) }
}

function prepareFile(file: ChangedFile, path: string, id: string): Item {
  const lines = parseDiff(file.diff ?? '')
  const width = { all: 0, left: 0, right: 0 }
  for (const { kind, text } of lines) {
    if (kind === 'hunk') continue
    const wide = Math.min(columns(text), MAX_LINE)
    if (kind !== 'added') width.left = Math.max(width.left, wide)
    if (kind !== 'removed') width.right = Math.max(width.right, wide)
  }
  width.all = Math.max(width.left, width.right)
  const startsFolded = file.change === 'deleted' || file.generated || lines.length > LONG_FILE
  return { id, path, file, lines, pairs: pairLines(lines), width, startsFolded }
}

/** How much of a line is shown: browsers get slow with one that has a whole program in it. */
export const MAX_LINE = 10_000

/** Adds up the files' added and removed lines, of those that say. */
export function countLines(files: ChangedFile[]): { added: number; removed: number } {
  const total = { added: 0, removed: 0 }
  for (const { added, removed } of files) {
    total.added += added ?? 0
    total.removed += removed ?? 0
  }
  return total
}

/** Why there are no lines to show, if there are none. `elsewhere`: the merge request's page has more. */
export function whyNoLines({ file, lines }: Item): { why: string; elsewhere: boolean } | null {
  if (file.no_diff === 'binary') return { why: 'It’s a binary file, so it has no lines to show.', elsewhere: true }
  if (file.no_diff === 'too_large') return { why: 'Its changes are too large to be shown here.', elsewhere: true }
  if (file.diff === null || (lines.length === 0 && file.diff.trim())) {
    return { why: 'Its changes can’t be shown here.', elsewhere: true }
  }
  if (lines.length > 0) return null
  if (file.change === 'renamed') return { why: 'It was only renamed. Its lines are the same.', elsewhere: false }
  if (file.change === 'changed') return { why: 'None of its lines changed.', elsewhere: false }
  return { why: 'It’s empty.', elsewhere: false }
}

/**
 * How far down the window the line is that marks the file being read: near the top, but moving down
 * while the page scrolls through its last window, as the last files never get to the top.
 */
export function readingLine(scrolled: number, scrollable: number, height: number): number {
  const top = Math.min(40, height)
  const last = Math.min(scrollable, height)
  if (last <= 0) return top
  const through = Math.max(0, 1 - (scrollable - scrolled) / last)
  return top + (height - top) * Math.min(1, through)
}
