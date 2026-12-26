import { Fragment, type Mark, type Node } from 'prosemirror-model'
import { childrenOf, Source } from '../editor/markdown'
import { isList, isMermaid, schema } from '../editor/schema'

const n = schema.nodes

export type Change = 'removed' | 'added'
/** A part of the compared document: whole blocks, items, rows or cells, or text within one. */
export type Range = { from: number; to: number; change: Change; whole: boolean }
export type Compared = { doc: Node; ranges: Range[] }

/** Changes more than this many steps apart are shown as one, rather than looked at for minutes. */
const MAX_STEPS = 1500
/** With more pairs of blocks than this, only those at the same place are looked at. */
const MAX_PAIRS = 250_000
/** How much of their words two blocks must share (0 to 1) to be one that was edited. */
const ALIKE = 0.35

/** The places of the longest run of equal items two lists have in common, in order (Myers). */
export function common(a: readonly string[], b: readonly string[]): [number, number][] {
  let start = 0
  while (start < a.length && start < b.length && a[start] === b[start]) start++
  let tail = 0
  while (tail < a.length - start && tail < b.length - start && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++
  const pairs: [number, number][] = []
  for (let at = 0; at < start; at++) pairs.push([at, at])
  pairs.push(...middle(a, b, start, a.length - tail, b.length - tail))
  for (let at = tail; at > 0; at--) pairs.push([a.length - at, b.length - at])
  return pairs
}

function middle(a: readonly string[], b: readonly string[], start: number, aEnd: number, bEnd: number): [number, number][] {
  const width = aEnd - start
  const height = bEnd - start
  if (!width || !height) return []
  const most = Math.min(width + height, MAX_STEPS)
  /** How far each diagonal (from `-most`) got, and the same before each step. */
  const reach = new Int32Array(2 * most + 3)
  const trace: Int32Array[] = []
  const at = most + 1
  for (let steps = 0; steps <= most; steps++) {
    trace.push(reach.slice(at - steps - 1, at + steps + 2))
    for (let k = -steps; k <= steps; k += 2) {
      const down = k === -steps || (k !== steps && reach[at + k - 1] < reach[at + k + 1])
      let x = down ? reach[at + k + 1] : reach[at + k - 1] + 1
      while (x < width && x - k < height && a[start + x] === b[start + x - k]) x++
      reach[at + k] = x
      if (x >= width && x - k >= height) return walkBack(trace, start, width, height)
    }
  }
  return []
}

function walkBack(trace: Int32Array[], start: number, width: number, height: number): [number, number][] {
  const pairs: [number, number][] = []
  let x = width
  let y = height
  for (let steps = trace.length - 1; steps >= 0; steps--) {
    const reach = (k: number) => trace[steps][k + steps + 1]
    const k = x - y
    const down = k === -steps || (k !== steps && reach(k - 1) < reach(k + 1))
    const fromX = steps === 0 ? 0 : down ? reach(k + 1) : reach(k - 1)
    const fromY = steps === 0 ? 0 : fromX - (down ? k + 1 : k - 1)
    while (x > fromX && y > fromY) pairs.push([start + --x, start + --y])
    x = fromX
    y = fromY
  }
  return pairs.reverse()
}

/** What of a node's attributes shows on the page. How its Markdown is written doesn't. */
function look(node: Node): unknown[] {
  const { attrs } = node
  if (node.type === n.heading) return [attrs.level]
  if (node.type === n.ordered_list) return [attrs.start]
  if (node.type === n.code_block) return [attrs.lang]
  if (node.type === n.raw_block) return [attrs.kind]
  if (node.type === n.footnote || node.type === n.footnote_ref) return [attrs.label]
  if (node.type === n.image) return [attrs.src, attrs.alt, attrs.title]
  if (node.type === n.raw_inline) return [attrs.value]
  return []
}

/** The marks as they show: a line break of the source is only a space. */
const markKey = (marks: readonly Mark[]) =>
  JSON.stringify(marks.filter((mark) => mark.type !== schema.marks.wrap).map((mark) => [mark.type.name, mark.attrs.href, mark.attrs.title]))

const keys = new WeakMap<Node, string>()

/** The same for two nodes that look the same on the page. */
function keyOf(node: Node): string {
  let key = keys.get(node)
  if (key !== undefined) return key
  const parts: unknown[] = [node.type.name, look(node)]
  if (node.type === n.list_item) parts.push(node.attrs.checked)
  let text: { marks: string; text: string } | null = null
  node.forEach((child) => {
    if (!child.isText) {
      text = null
      parts.push(keyOf(child), markKey(child.marks))
      return
    }
    const marks = markKey(child.marks)
    if (text?.marks === marks) text.text += child.text
    else parts.push((text = { marks, text: child.text! }))
  })
  key = JSON.stringify(parts)
  keys.set(node, key)
  return key
}

const segmenter = new Intl.Segmenter(undefined, { granularity: 'word' })

const words = new WeakMap<Node, Map<string, number>>()

/** How often each word (or image, and the like) is in a node. */
function wordsOf(node: Node): Map<string, number> {
  let counts = words.get(node)
  if (counts) return counts
  counts = new Map()
  const add = (word: string) => counts!.set(word, (counts!.get(word) ?? 0) + 1)
  node.descendants((child) => {
    if (child.isText) {
      for (const { segment, isWordLike } of segmenter.segment(child.text!)) if (isWordLike) add(segment)
    } else if (child.isLeaf) add(keyOf(child))
  })
  words.set(node, counts)
  return counts
}

function likeness(a: Node, b: Node): number {
  const [few, many] = [wordsOf(a), wordsOf(b)].sort((x, y) => x.size - y.size)
  let shared = 0
  let all = 0
  for (const [word, count] of few) {
    shared += Math.min(count, many.get(word) ?? 0)
    all += count
  }
  for (const count of many.values()) all += count
  // Without a word in either, e.g. a line of dashes: nothing tells them apart.
  return all ? (2 * shared) / all : 1
}

/** How much `next` is `old` after an edit; 0 when it's shown as another one in its place. */
function kinship(old: Node, next: Node): number {
  if (old.type !== next.type || old.isLeaf || JSON.stringify(look(old)) !== JSON.stringify(look(next))) return 0
  // A diagram of both texts mixed would be neither.
  if (isMermaid(old)) return 0
  const alike = likeness(old, next)
  // Of a list or a table, some of it is enough: the rest is told apart within it.
  return alike >= (isList(old) || old.type === n.table ? ALIKE / 3 : ALIKE) ? alike : 0
}

type Step = { old: Node | null; next: Node | null; same: boolean }

/** Goes through two lists of nodes side by side: what stayed, was edited, removed or added. */
function steps(olds: Node[], nexts: Node[]): Step[] {
  const out: Step[] = []
  let [a, b] = [0, 0]
  for (const [i, j] of [...common(olds.map(keyOf), nexts.map(keyOf)), [olds.length, nexts.length]]) {
    out.push(...pairUp(olds.slice(a, i), nexts.slice(b, j)))
    if (i < olds.length) out.push({ old: olds[i], next: nexts[j], same: true })
    a = i + 1
    b = j + 1
  }
  return out
}

/** Finds the edited ones among nodes that all changed: the pairs in order that are most alike. */
function pairUp(olds: Node[], nexts: Node[]): Step[] {
  if (olds.length * nexts.length > MAX_PAIRS && olds.length === nexts.length) {
    return olds.flatMap((old, at): Step[] => {
      const next = nexts[at]
      if (kinship(old, next)) return [{ old, next, same: false }]
      return [
        { old, next: null, same: false },
        { old: null, next, same: false },
      ]
    })
  }
  const out: Step[] = []
  const width = nexts.length + 1
  const weigh = olds.length * nexts.length <= MAX_PAIRS
  /** The best sum for what's left from each pair of places on. */
  const best = new Float64Array(weigh ? (olds.length + 1) * width : 0)
  const kin = new Float64Array(best.length)
  if (weigh) {
    for (let i = olds.length - 1; i >= 0; i--) {
      for (let j = nexts.length - 1; j >= 0; j--) {
        const at = i * width + j
        kin[at] = kinship(olds[i], nexts[j])
        best[at] = Math.max(best[at + width], best[at + 1], kin[at] ? kin[at] + best[at + width + 1] : 0)
      }
    }
  }
  let from = 0
  let to = 0
  const single = (i: number, j: number) => {
    for (; from < i; from++) out.push({ old: olds[from], next: null, same: false })
    for (; to < j; to++) out.push({ old: null, next: nexts[to], same: false })
  }
  for (let i = 0, j = 0; weigh && i < olds.length && j < nexts.length; ) {
    const at = i * width + j
    if (kin[at] && best[at] === kin[at] + best[at + width + 1]) {
      single(i, j)
      out.push({ old: olds[i++], next: nexts[j++], same: false })
      from = i
      to = j
    } else if (best[at] === best[at + width]) i++
    else j++
  }
  single(olds.length, nexts.length)
  return out
}

/** Nodes put one after the other, with what changed among them. */
class Builder {
  readonly nodes: Node[] = []
  readonly ranges: Range[] = []
  private size = 0

  add(node: Node, change: Change | null = null, whole = true) {
    const last = this.ranges.at(-1)
    const to = this.size + node.nodeSize
    if (change && !whole && last?.change === change && !last.whole && last.to === this.size) last.to = to
    else if (change) this.ranges.push({ from: this.size, to, change, whole })
    this.nodes.push(node)
    this.size = to
  }

  /** Adds `node` with what's in `inner` as its content. */
  nest(node: Node, inner: Builder) {
    for (const range of inner.ranges) this.ranges.push({ ...range, from: range.from + this.size + 1, to: range.to + this.size + 1 })
    const made = node.copy(Fragment.fromArray(inner.nodes))
    this.nodes.push(made)
    this.size += made.nodeSize
  }
}

function mergeBlocks(out: Builder, olds: Node[], nexts: Node[]) {
  for (const { old, next, same } of steps(olds, nexts)) {
    if (same) out.add(next!)
    else if (old && next) mergePair(out, old, next)
    else out.add((old ?? next)!, old ? 'removed' : 'added')
  }
}

/** An edited block, item or the like. */
function mergePair(out: Builder, old: Node, next: Node) {
  const inner = new Builder()
  if (next.inlineContent) mergeText(inner, old, next)
  else if (next.type === n.table) mergeTable(inner, old, next)
  // A cell has one paragraph, however different its text.
  else if (old.childCount === 1 && next.childCount === 1 && next.type.spec.content === 'paragraph') mergePair(inner, old.child(0), next.child(0))
  else if (next.type === n.list_item && old.attrs.checked !== next.attrs.checked) {
    // A task that was checked, or stopped being one: its line as it was and as it is. What's
    // nested under it is compared as ever.
    const [was, ...wasUnder] = childrenOf(old)
    const [is, ...under] = childrenOf(next)
    out.add(old.copy(Fragment.from(was)), 'removed')
    inner.add(is, 'added')
    mergeBlocks(inner, wasUnder, under)
  } else mergeBlocks(inner, childrenOf(old), childrenOf(next))
  out.nest(next, inner)
}

type Token = { node: Node; key: string }

function tokensOf(node: Node): Token[] {
  const tokens: Token[] = []
  node.forEach((child) => {
    const marks = markKey(child.marks)
    if (!child.isText) return tokens.push({ node: child, key: `${keyOf(child)} ${marks}` })
    for (const { segment } of segmenter.segment(child.text!)) tokens.push({ node: schema.text(segment, child.marks), key: `${segment} ${marks}` })
  })
  return tokens
}

/** Two texts in one, with the words that were removed before those that replaced them. */
function mergeText(out: Builder, old: Node, next: Node) {
  const olds = tokensOf(old)
  const nexts = tokensOf(next)
  type Run = { removed: Token[]; added: Token[]; then: Token[] }
  const runs: Run[] = [{ removed: [], added: [], then: [] }]
  let [a, b] = [0, 0]
  const pairs = common(
    olds.map((token) => token.key),
    nexts.map((token) => token.key),
  )
  for (const [i, j] of [...pairs, [olds.length, nexts.length]]) {
    if (a < i || b < j) runs.push({ removed: olds.slice(a, i), added: nexts.slice(b, j), then: [] })
    if (j < nexts.length) runs.at(-1)!.then.push(nexts[j])
    a = i + 1
    b = j + 1
  }
  // Several words in a row that were replaced read as one change, not one per word.
  for (let at = runs.length - 1; at > 1; at--) {
    const [before, run] = [runs[at - 1], runs[at]]
    const space = before.then.every(({ node }) => node.isText && /^[^\S\n]+$/.test(node.text!))
    const both = before.removed.length + run.removed.length && before.added.length + run.added.length
    if (!space || !both) continue
    runs.splice(at - 1, 2, {
      removed: [...before.removed, ...before.then, ...run.removed],
      added: [...before.added, ...before.then, ...run.added],
      then: run.then,
    })
  }
  for (const { removed, added, then } of runs) {
    for (const { node } of removed) out.add(node, 'removed', false)
    for (const { node } of added) out.add(node, 'added', false)
    for (const { node } of then) out.add(node)
  }
}

/** Two tables in one, with the columns and rows of both. */
function mergeTable(out: Builder, old: Node, next: Node) {
  const [oldHead, ...oldRows] = childrenOf(old)
  const [head, ...rows] = childrenOf(next)
  const [oldNames, names] = [childrenOf(oldHead), childrenOf(head)]
  /** The columns by their places in the two. Between those that kept their name, they're renamed. */
  const columns: [number | null, number | null][] = []
  let [a, b] = [0, 0]
  for (const [i, j] of [...common(oldNames.map(keyOf), names.map(keyOf)), [oldNames.length, names.length]]) {
    while (a < i && b < j) columns.push([a++, b++])
    while (a < i) columns.push([a++, null])
    while (b < j) columns.push([null, b++])
    if (i < oldNames.length) columns.push([i, j])
    a = i + 1
    b = j + 1
  }
  const kept = columns.every(([i, j]) => i !== null && j !== null)

  const row = (was: Node | null, is: Node | null) => {
    const change = was && is ? null : was ? 'removed' : 'added'
    const only = (was ?? is)!
    if (change && kept) return out.add(only, change)
    const inner = new Builder()
    for (const [i, j] of columns) {
      const from = i === null ? null : (was?.maybeChild(i) ?? null)
      const to = j === null ? null : (is?.maybeChild(j) ?? null)
      if (from && to) mergePair(inner, from, to)
      else if (from || to) inner.add((from ?? to)!, change ?? (from ? 'removed' : 'added'))
      else inner.add(only.child(0).type.createAndFill()!)
    }
    out.nest(only, inner)
  }
  row(oldHead, head)
  for (const step of steps(oldRows, rows)) {
    if (step.same && kept) out.add(step.next!)
    else row(step.old, step.next)
  }
}

const blocksOf = (markdown: string) => (markdown.trim() ? childrenOf(new Source(markdown).doc) : [])

/** Compares a page's Markdown as it was with what it became: one document that has both. */
export function compare(old: string, next: string): Compared {
  const out = new Builder()
  mergeBlocks(out, blocksOf(old), blocksOf(next))
  return { doc: n.doc.create(null, out.nodes.length ? out.nodes : n.paragraph.create()), ranges: out.ranges }
}

/** Compares two titles: their words, in order, with what changed. */
export function compareTitles(old: string, next: string): { text: string; change: Change | null }[] {
  const paragraph = (text: string) => n.paragraph.create(null, text ? schema.text(text) : null)
  const out = new Builder()
  mergeText(out, paragraph(old), paragraph(next))
  const parts: { text: string; change: Change | null }[] = []
  let pos = 0
  for (const node of out.nodes) {
    const change = out.ranges.find((range) => range.from <= pos && pos < range.to)?.change ?? null
    const last = parts.at(-1)
    if (last && last.change === change) last.text += node.text
    else parts.push({ text: node.text!, change })
    pos += node.nodeSize
  }
  return parts
}
