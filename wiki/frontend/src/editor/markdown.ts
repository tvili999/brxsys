import type { AlignType, List, ListItem, Nodes, PhrasingContent, RootContent } from 'mdast'
import { fromMarkdown } from 'mdast-util-from-markdown'
import { gfmFromMarkdown, gfmToMarkdown } from 'mdast-util-gfm'
import { defaultHandlers, toMarkdown, type Handle, type Join, type Options, type State } from 'mdast-util-to-markdown'
import { gfm } from 'micromark-extension-gfm'
import { Fragment, type Mark, type Node } from 'prosemirror-model'
import { isList, schema, type Align, type LinkAttrs } from './schema'

/**
 * Markdown to the editor's document and back. What isn't edited keeps its source, character by
 * character: the blocks of a page, and within them the items of a list and the rows of a table.
 * Only what changed is written anew.
 */

const n = schema.nodes
const m = schema.marks

export const parseTree = (source: string) =>
  fromMarkdown(source, { extensions: [gfm()], mdastExtensions: [gfmFromMarkdown()] })

const LINE_BREAK = /\r\n|\r|\n/

// Reading

/** The definitions of a tree, for the links and images that name one. */
type Targets = Map<string, { url: string; title: string | null }>

function targetsOf(tree: Nodes, targets: Targets = new Map()): Targets {
  if (tree.type === 'definition' && !targets.has(tree.identifier)) {
    targets.set(tree.identifier, { url: tree.url, title: tree.title ?? null })
  }
  if ('children' in tree) for (const child of tree.children) targetsOf(child, targets)
  return targets
}

const offset = (node: Nodes) => node.position?.start.offset ?? 0
const plain = (node: Nodes): string => ('value' in node ? node.value : 'children' in node ? node.children.map(plain).join('') : '')

class Reader {
  private readonly source: string
  private readonly targets: Targets

  constructor(source: string, tree: Nodes) {
    this.source = source
    this.targets = targetsOf(tree)
  }

  blocks(children: Nodes[]): Node[] {
    return children.map((child) => this.block(child))
  }

  /** At least one block, where the document needs one. */
  private filled(children: Nodes[]) {
    return children.length ? this.blocks(children) : [n.paragraph.create()]
  }

  block(node: Nodes): Node {
    switch (node.type) {
      case 'paragraph':
        return n.paragraph.create(null, this.inline(node.children))
      case 'heading':
        return n.heading.create({ level: node.depth }, this.inline(node.children))
      case 'blockquote':
        return n.blockquote.create(null, this.filled(node.children))
      case 'thematicBreak':
        return n.horizontal_rule.create()
      case 'code':
        return n.code_block.create({ lang: node.lang ?? '', meta: node.meta ?? null }, text(node.value))
      case 'list': {
        const numbers = node.children.map((item) => /^(?:([-*+])|(\d+)([.)]))/.exec(this.source.slice(offset(item))))
        const marker = numbers[0]?.[1] ?? numbers[0]?.[3] ?? null
        const spread = node.spread ?? false
        const items = node.children.map((item) =>
          n.list_item.create({ checked: item.checked ?? null, spread: item.spread ?? false }, this.filled(item.children)),
        )
        if (!node.ordered) return n.bullet_list.create({ marker, spread }, items)
        const same = numbers.length > 1 && numbers[0]?.[2] === numbers[1]?.[2]
        return n.ordered_list.create({ marker, spread, start: node.start ?? 1, same }, items)
      }
      case 'table': {
        const columns = Math.max(...node.children.map((row) => row.children.length))
        return n.table.create(
          null,
          node.children.map((row, index) =>
            n.table_row.create(
              null,
              Array.from({ length: columns }, (_, column) =>
                (index ? n.table_cell : n.table_header).create(
                  { align: node.align?.[column] ?? null },
                  n.paragraph.create(null, this.inline(row.children[column]?.children ?? [])),
                ),
              ),
            ),
          ),
        )
      }
      case 'footnoteDefinition':
        return n.footnote.create({ identifier: node.identifier, label: node.label ?? node.identifier }, this.filled(node.children))
      case 'html':
        return n.raw_block.create({ kind: 'HTML' }, text(node.value))
      case 'definition':
        return n.raw_block.create({ kind: 'Link target' }, text(write(node)))
      default:
        // Nothing else comes out of the parser.
        return n.raw_block.create({ kind: node.type }, text(write(node)))
    }
  }

  inline(children: PhrasingContent[]): Node[] {
    const out = children.flatMap((child) => this.phrase(child, []))
    // An empty task has nothing but a space.
    return out.length === 1 && out[0].isText && !out[0].marks.length && !out[0].text!.trim() ? [] : out
  }

  private phrase(node: PhrasingContent, marks: readonly Mark[]): Node[] {
    const within = (mark: Mark, children: PhrasingContent[]) => {
      const inner = mark.addToSet(marks)
      return children.flatMap((child) => this.phrase(child, inner))
    }
    switch (node.type) {
      case 'text':
        return node.value.split(LINE_BREAK).flatMap((line, index) => [
          ...(index ? [schema.text(' ', m.wrap.create().addToSet(marks))] : []),
          ...(line ? [schema.text(line, marks)] : []),
        ])
      case 'strong':
        return within(m.strong.create(), node.children)
      case 'emphasis':
        return within(m.em.create(), node.children)
      case 'delete':
        return within(m.strike.create(), node.children)
      case 'inlineCode':
        return node.value ? [schema.text(node.value, m.code.create().addToSet(marks))] : []
      case 'break':
        return [n.hard_break.create(null, null, marks)]
      case 'html':
        return [
          /^<br\s*\/?>$/i.test(node.value)
            ? n.hard_break.create({ html: node.value }, null, marks)
            : n.raw_inline.create({ value: node.value }, null, marks),
        ]
      case 'link': {
        // Without a text there'd be nothing to see, nor to keep it on.
        if (!node.children.length) return [n.raw_inline.create({ value: write(node) }, null, marks)]
        const start = this.source[offset(node)]
        const bare = !node.position || (start !== '[' && start !== '<')
        return within(m.link.create({ href: node.url, title: node.title ?? null, bare }), node.children)
      }
      case 'image':
        return [n.image.create({ src: node.url, alt: node.alt ?? '', title: node.title ?? null }, null, marks)]
      case 'linkReference':
      case 'imageReference': {
        if (node.type === 'linkReference' && !node.children.length) return [n.raw_inline.create({ value: write(node) }, null, marks)]
        const target = this.targets.get(node.identifier) ?? { url: '', title: null }
        const ref = { identifier: node.identifier, label: node.label ?? node.identifier, type: node.referenceType }
        return node.type === 'linkReference'
          ? within(m.link.create({ href: target.url, title: target.title, ref }), node.children)
          : [n.image.create({ src: target.url, alt: node.alt ?? '', title: target.title, ref }, null, marks)]
      }
      case 'footnoteReference':
        return [n.footnote_ref.create({ identifier: node.identifier, label: node.label ?? node.identifier }, null, marks)]
      default:
        return [schema.text(write(node), marks)]
    }
  }
}

const text = (value: string) => (value ? schema.text(value.replace(/\r\n?/g, '\n')) : null)

/** Markdown as blocks, e.g. to paste. */
export function parseBlocks(source: string): Node[] {
  const tree = parseTree(source)
  return new Reader(source, tree).blocks(tree.children)
}

// Writing

type Style = Pick<Options, 'emphasis' | 'strong' | 'rule'>

const other = (marker: string) => ({ '-': '*', '*': '-', '+': '-', '.': ')', ')': '.' })[marker] ?? '-'

/** What a list's marker is in the source, on the tree's nodes, which have no place for it. */
type ListData = { marker?: string | null; same?: boolean }
const listData = (node: Nodes) => (node.data ?? {}) as ListData

const listHandler: Handle = (node, parent, state, info) => {
  const exit = state.enter('list')
  const outer = state.bulletCurrent
  let marker = listData(node).marker ?? (node.ordered ? '.' : '-')
  // The same one as the list before would continue that; as the list this one starts an item of,
  // `- - -` would be a divider.
  if (state.bulletLastUsed === marker) marker = other(marker)
  if (!node.ordered && outer === marker && parent?.type === 'listItem' && parent.children[0] === node) marker = other(marker)
  state.bulletCurrent = marker
  const value = state.containerFlow(node, info)
  state.bulletLastUsed = marker
  state.bulletCurrent = outer
  exit()
  return value
}

const listItemHandler: Handle = (node, list, state, info) => {
  const parent = list as List
  const number = (parent.start ?? 1) + (listData(parent).same ? 0 : parent.children.indexOf(node))
  const bullet = parent.ordered ? `${number}${state.bulletCurrent}` : (state.bulletCurrent ?? '-')
  const indent = ' '.repeat(bullet.length + 1)
  const tracker = state.createTracker(info)
  tracker.move(`${bullet} `)
  tracker.shift(indent.length)
  const exit = state.enter('listItem')
  const last = state.bulletLastUsed
  state.bulletLastUsed = undefined
  const value = state.indentLines(state.containerFlow(node, tracker.current()), (line, index, blank) =>
    index ? (blank ? '' : indent + line) : blank ? bullet : `${bullet} ${line}`,
  )
  state.bulletLastUsed = last
  exit()
  return value
}

const ruleHandler: Handle = (_node, _parent, state) => {
  const rule = state.options.rule ?? '-'
  // `- ---` would be one divider, not one in a list.
  return (state.bulletCurrent === rule && state.stack.includes('listItem') ? '_' : rule).repeat(3)
}

/**
 * Text, without the escapes that only make it harder to read for people and sessions: of an
 * underscore within a word, and of an address, which reads as a link either way. An address goes on
 * until a space, though, with whatever escapes and markers come before that.
 */
const textHandler: Handle = (node, _parent, state, info) =>
  state
    .safe(node.value, info)
    .replace(/(?<=[\p{L}\p{N}])\\_(?=[\p{L}\p{N}])/gu, '_')
    .replace(/(?<=[\w+.-])\\@(?=[\w.-])/g, '@')
    .replace(/(?<=https?)\\(:\/\/[^\s\\&*~`<>|]*)(?=(\s|$))|(?<=www)\\(\.[^\s\\&*~`<>|]*)(?=(\s|$))/gi, (all: string, a = '', aEnd = '', b = '', bEnd = '') =>
      aEnd || bEnd || /^\s?$/.test(info.after) ? a || b : all,
    )

const ADDRESS = /^(?:https?:\/\/|www\.)[a-z\d-]+(?:\.[a-z\d-]+)+(?::\d+)?(?:[/?#][^\s<>*~|()[\]\\]*)?$/i
const EMAIL = /^[\w+.-]+@[a-z\d-]+(?:\.[a-z\d-]+)*\.[a-z]+$/i

/** What a bare address links to, or null for text that isn't one as a whole. */
export function addressHref(address: string): string | null {
  if (EMAIL.test(address)) return `mailto:${address}`
  if (!ADDRESS.test(address) || /[!"&'),.:;<>?\]}_]$/.test(address)) return null
  return /^www/i.test(address) ? `http://${address}` : address
}

const linkHandler: Handle = Object.assign(
  ((node, parent, state, info) => {
    const address = plain(node)
    // One from the source can have a host of one word, which is a link too, with its scheme.
    const isAddress = addressHref(address) === node.url || (address === node.url && /^https?:\/\/[^\s<>*~|()[\]\\]*[\w/]$/i.test(address))
    if (node.data?.bare && !node.title && isAddress && node.children.every((child: Nodes) => child.type === 'text')) {
      const next = parent?.children[parent.children.indexOf(node) + 1]
      // A break's backslash would be part of it, too.
      const ends = next ? next.type === 'text' && /^[!"'),.:;?]*(\s|$)/.test(next.value) : /^[\s|]?$/.test(info.after)
      if (ends && /^[\s(*_~|]?$/.test(info.before)) return address
    }
    return defaultHandlers.link(node, parent, state, info)
  }) as Handle,
  // What it can start with: a backslash before it has to be escaped.
  { peek: (node: Nodes, _: unknown, state: State) => (node.data && 'bare' in node.data && node.data.bare ? '<' : defaultHandlers.link.peek(node as never, _ as never, state)) },
)

const rowText = (cells: string[]) => `| ${cells.join(' | ')} |`
const DELIMITERS = { left: ':--', center: ':-:', right: '--:' }
const delimiterRow = (align: readonly (AlignType | undefined)[]) => rowText(align.map((a) => (a ? DELIMITERS[a] : '---')))

const tableHandler: Handle = (node, _parent, state, info) => {
  const exit = state.enter('table')
  const rows: string[] = node.children.map((row: { children: Nodes[] }) =>
    rowText(row.children.map((cell) => state.handle(cell, row as never, state, info))),
  )
  exit()
  return [rows[0], delimiterRow(node.align), ...rows.slice(1)].join('\n')
}

const isBlankItem = (item: ListItem) => !item.children.length

/** Without a blank line, what comes after some blocks would become part of them. */
const join: Join = (left, right, parent) => {
  if (!('spread' in parent) || parent.spread || parent.type === 'list') return
  const starts =
    right.type === 'list'
      ? (left.type === 'paragraph' || left.type === 'heading') &&
        !isBlankItem(right.children[0]) &&
        right.children[0].children[0].type !== 'code' &&
        (!right.ordered || (right.start ?? 1) === 1)
      : left.type === 'paragraph' && (right.type === 'code' || (right.type === 'blockquote' && right.children[0]?.type === 'paragraph'))
  return starts ? 0 : 1
}

function write(node: Nodes, style: Style = {}): string {
  const value = toMarkdown(node, {
    ...style,
    rule: style.rule ?? '-',
    extensions: [gfmToMarkdown({ tableCellPadding: true })],
    handlers: {
      list: listHandler,
      listItem: listItemHandler,
      thematicBreak: ruleHandler,
      text: textHandler,
      link: linkHandler,
      table: tableHandler,
    },
    join: [join],
  })
  return value.endsWith('\n') ? value.slice(0, -1) : value
}

/** A stretch of a paragraph while it's put into a tree: text, or a node of its own. */
type Piece = { text?: string; node?: Node; marks: readonly Mark[] }

const SPACES = /^[ \t\n]*$/
const isSpace = (piece: Piece) => piece.text !== undefined && SPACES.test(piece.text) && !has(piece, 'code')
const has = (piece: Piece | undefined, name: string) => piece?.marks.some((mark) => mark.type.name === name) ?? false
const isBreak = (piece: Piece | undefined) => piece?.node?.type === n.hard_break && !piece.node.attrs.html

/** Spaces at an edge of bold text and the like go out of it: `**bold **` isn't bold. */
function hoistSpaces(pieces: Piece[]): Piece[] {
  let out = pieces
  for (const name of ['strike', 'em', 'strong']) {
    for (const reverse of [false, true]) {
      const next: Piece[] = []
      const order = reverse ? [...out].reverse() : out
      for (const piece of order) {
        const edge = has(piece, name) && !has(next[next.length - 1], name)
        const spaces = edge && piece.text !== undefined && !has(piece, 'code') ? (reverse ? /[ \t\n]*$/ : /^[ \t\n]*/).exec(piece.text)![0] : ''
        if (!spaces && !(edge && isBreak(piece))) {
          next.push(piece)
          continue
        }
        const marks = piece.marks.filter((mark) => mark.type.name !== name)
        if (!spaces) next.push({ ...piece, marks })
        else {
          next.push({ text: spaces, marks })
          const rest = reverse ? piece.text!.slice(0, -spaces.length) : piece.text!.slice(spaces.length)
          if (rest) next.push({ text: rest, marks: piece.marks })
        }
      }
      out = reverse ? next.reverse() : next
    }
  }
  return out
}

/** Spaces next to a line break, or at the ends of a paragraph, mean nothing. */
function trimSpaces(pieces: Piece[]): Piece[] {
  const breaks = (piece: Piece | undefined) => !piece || isBreak(piece) || (piece.text === '\n' && !has(piece, 'code'))
  let out = pieces
  for (const reverse of [false, true]) {
    const next: Piece[] = []
    for (const piece of reverse ? [...out].reverse() : out) {
      const last = next[next.length - 1]
      if (!breaks(last) || piece.text === undefined || has(piece, 'code')) {
        next.push(piece)
        continue
      }
      // Of two breaks of the source, or one at an end, one or none is left.
      const rest = reverse ? piece.text.replace(/[ \t\n]+$/, '') : piece.text.replace(/^[ \t\n]+/, '')
      if (rest) next.push({ ...piece, text: rest })
      else if (piece.text === '\n' && last && last.text !== '\n' && !isBreak(last)) next.push(piece)
    }
    // A break at the end would be a backslash.
    if (reverse) out = next.reverse()
    else {
      while (next.length && (isBreak(next[next.length - 1]) || isSpace(next[next.length - 1]))) next.pop()
      out = next
    }
  }
  return out
}

class Writer {
  private readonly style: Style
  private readonly hasTarget: (identifier: string) => boolean

  constructor(style: Style, hasTarget: (identifier: string) => boolean) {
    this.style = style
    this.hasTarget = hasTarget
  }

  /** A block's Markdown, whole. */
  block(node: Node, data?: ListData): string {
    const tree = this.tree(node)
    if (data) tree.data = { ...tree.data, ...data } as never
    return write(tree, this.style)
  }

  /** An item of a list, with its marker. */
  item(list: Node, item: Node, number: number, marker: string): string {
    const tree = {
      type: 'list' as const,
      ordered: list.type === n.ordered_list,
      start: number,
      spread: false,
      children: [this.tree(item) as ListItem],
      data: { marker } as never,
    }
    return write(tree, this.style)
  }

  row(row: Node): string {
    return rowText(childrenOf(row).map((cell) => write(this.cell(cell), this.style)))
  }

  private cell(cell: Node) {
    return { type: 'tableCell' as const, children: this.inline(cell.firstChild!, true) }
  }

  private children(node: Node): RootContent[] {
    const out: RootContent[] = []
    node.forEach((child) => {
      if (!isBlank(child)) out.push(this.tree(child) as RootContent)
    })
    return out
  }

  private tree(node: Node): Nodes {
    switch (node.type) {
      case n.paragraph:
        return { type: 'paragraph', children: this.inline(node) }
      case n.heading:
        return { type: 'heading', depth: node.attrs.level, children: this.inline(node) }
      case n.blockquote:
        return { type: 'blockquote', children: this.children(node) as never }
      case n.horizontal_rule:
        return { type: 'thematicBreak' }
      case n.code_block:
        return { type: 'code', lang: node.attrs.lang || null, meta: node.attrs.lang ? node.attrs.meta : null, value: node.textContent }
      case n.raw_block:
        return { type: 'html', value: node.textContent }
      case n.footnote:
        return { type: 'footnoteDefinition', identifier: node.attrs.identifier, label: node.attrs.label, children: this.children(node) as never }
      case n.bullet_list:
      case n.ordered_list: {
        const { marker, same, spread, start } = node.attrs
        const items: ListItem[] = []
        node.forEach((item) => items.push(this.tree(item) as ListItem))
        const list = { type: 'list' as const, spread, children: items, data: { marker, same } as never }
        return node.type === n.ordered_list ? { ...list, ordered: true, start } : { ...list, ordered: false }
      }
      case n.list_item: {
        const { checked, spread } = node.attrs
        const children = this.children(node)
        // A checkbox is written at the start of a paragraph.
        if (checked !== null && children[0]?.type !== 'paragraph') children.unshift({ type: 'paragraph', children: [] })
        return { type: 'listItem', checked, spread, children: children as never }
      }
      case n.table: {
        const rows = childrenOf(node)
        return {
          type: 'table',
          align: childrenOf(rows[0]).map((cell) => cell.attrs.align),
          children: rows.map((row) => ({ type: 'tableRow', children: childrenOf(row).map((cell) => this.cell(cell)) })),
        }
      }
      default:
        throw new Error(`no Markdown for ${node.type.name}`)
    }
  }

  private inline(block: Node, inCell = false): PhrasingContent[] {
    const pieces: Piece[] = []
    block.forEach((child) => {
      if (!child.isText) return void pieces.push({ node: child, marks: child.marks })
      const marks = child.marks.filter((mark) => mark.type !== m.wrap)
      const wraps = marks.length !== child.marks.length && SPACES.test(child.text!)
      // In a table everything is on one line.
      pieces.push({ text: wraps && !inCell ? '\n' : child.text!, marks })
    })
    return this.nest(trimSpaces(hoistSpaces(pieces)), [], inCell)
  }

  /** Pieces with their marks as nested nodes, the mark that goes on longest outside. */
  private nest(pieces: Piece[], open: readonly Mark[], inCell: boolean): PhrasingContent[] {
    const out: PhrasingContent[] = []
    let at = 0
    while (at < pieces.length) {
      const piece = pieces[at]
      let end = at + 1
      let outer: Mark | null = null
      for (const mark of piece.marks) {
        if (mark.type === m.code || mark.isInSet(open)) continue
        let to = at + 1
        while (to < pieces.length && mark.isInSet(pieces[to].marks)) to++
        // A bare address has nothing but its text within.
        if (!outer || to > end || (to === end && outer.attrs.bare)) [outer, end] = [mark, to]
      }
      if (outer) {
        out.push(this.marked(outer, this.nest(pieces.slice(at, end), [...open, outer], inCell)))
        at = end
        continue
      }
      const last = out[out.length - 1]
      if (piece.node) out.push(this.leaf(piece.node, inCell))
      else if (has(piece, 'code')) {
        if (last?.type === 'inlineCode') last.value += piece.text
        else out.push({ type: 'inlineCode', value: piece.text! })
      } else if (last?.type === 'text') last.value += piece.text
      else out.push({ type: 'text', value: piece.text! })
      at++
    }
    return out
  }

  private marked(mark: Mark, children: PhrasingContent[]): PhrasingContent {
    if (mark.type === m.strong) return { type: 'strong', children }
    if (mark.type === m.em) return { type: 'emphasis', children }
    if (mark.type === m.strike) return { type: 'delete', children }
    const { href, title, ref, bare } = mark.attrs as LinkAttrs
    if (ref && this.hasTarget(ref.identifier)) {
      return { type: 'linkReference', identifier: ref.identifier, label: ref.label, referenceType: ref.type, children: children as never }
    }
    return { type: 'link', url: href, title, children: children as never, data: { bare } as never }
  }

  private leaf(node: Node, inCell: boolean): PhrasingContent {
    const { attrs } = node
    switch (node.type) {
      case n.hard_break:
        return attrs.html || inCell ? { type: 'html', value: attrs.html ?? '<br>' } : { type: 'break' }
      case n.raw_inline:
        return { type: 'html', value: attrs.value }
      case n.footnote_ref:
        return { type: 'footnoteReference', identifier: attrs.identifier, label: attrs.label }
      default: {
        const { src, alt, title, ref } = attrs
        return ref && this.hasTarget(ref.identifier)
          ? { type: 'imageReference', identifier: ref.identifier, label: ref.label, referenceType: ref.type, alt }
          : { type: 'image', url: src, alt, title }
      }
    }
  }
}

export const childrenOf = (node: Node): Node[] => {
  const out: Node[] = []
  node.forEach((child) => out.push(child))
  return out
}

/** An empty line isn't in the Markdown: there, blocks are always apart. */
function isBlank(node: Node): boolean {
  if (node.type === n.raw_block) return !node.textContent.trim()
  if (node.type !== n.paragraph) return false
  let blank = true
  node.forEach((child) => {
    if (child.isText ? !SPACES.test(child.text!) || m.code.isInSet(child.marks) : child.type !== n.hard_break || child.attrs.html) blank = false
  })
  return blank
}

// Keeping the source

/** The parts of something as they were read: each with its source, and what's between them. */
type Parts = {
  nodes: Node[]
  /** The source of each, without the white space after it. */
  texts: string[]
  /** What's before each; the first one's is what the whole starts with. */
  gaps: string[]
  tail: string
}

function partsOf(source: string, nodes: Node[], starts: number[], from: number, to: number): Parts {
  // From where its line starts: an indent is a part's own.
  const lines = starts.map((start) => Math.max(source.lastIndexOf('\n', start - 1), source.lastIndexOf('\r', start - 1), from - 1) + 1)
  const texts: string[] = []
  const gaps = [source.slice(from, lines[0] ?? to)]
  lines.forEach((start, index) => {
    const part = source.slice(start, lines[index + 1] ?? to)
    texts.push(part.trimEnd())
    gaps.push(part.slice(texts[index].length))
  })
  return { nodes, texts, gaps, tail: gaps.pop()! }
}

/** Where a node comes from: the index of the part it was, and whether it still is exactly that. */
type Origin = { index: number; same: boolean }

/** Finds each node among the parts. One that was edited in place is told by its neighbours. */
export function originsOf(nodes: Node[], parts: Node[]): (Origin | null)[] {
  const origins: (Origin | null)[] = nodes.map(() => null)
  const match = (at: number, index: number) => {
    origins[at] = { index, same: true }
    // Found at once the next time (e.g. after an undo, which makes an equal node).
    if (parts[index] !== nodes[at]) {
      const known = inner.get(parts[index])
      if (known) inner.set(nodes[at], known)
      parts[index] = nodes[at]
    }
  }
  let start = 0
  while (start < nodes.length && start < parts.length && parts[start].eq(nodes[start])) match(start, start++)
  let end = nodes.length
  let partEnd = parts.length
  while (end > start && partEnd > start && parts[partEnd - 1].eq(nodes[end - 1])) match(--end, --partEnd)
  let from = start
  for (let at = start; at < end; at++) {
    for (let index = from; index < partEnd; index++) {
      if (!parts[index].eq(nodes[at])) continue
      match(at, index)
      from = index + 1
      break
    }
  }
  for (let at = start; at < end; ) {
    if (origins[at]) {
      at++
      continue
    }
    let to = at
    while (to < end && !origins[to]) to++
    const before = at ? origins[at - 1]!.index + 1 : 0
    const after = to < nodes.length ? origins[to]!.index : parts.length
    if (after - before === to - at) for (let i = at; i < to; i++) origins[i] = { index: before + i - at, same: false }
    at = to
  }
  return origins
}

/** The parts of the lists and tables of the pages that are open. */
const inner = new WeakMap<Node, Parts & { delimiter?: string }>()

const markerOf = (list: Node): string => list.attrs.marker ?? (list.type === n.ordered_list ? '.' : '-')

/** An HTML comment and the like goes on until its end, however far that is. */
function closed(html: string): string {
  const ends: [RegExp, string][] = [
    [/^\s*<!--/, '-->'],
    [/^\s*<\?/, '?>'],
    [/^\s*<!\[CDATA\[/, ']]>'],
    [/^\s*<![a-z]/i, '>'],
  ]
  const tag = /^\s*<(script|pre|style|textarea)(?=[\s>]|$)/i.exec(html)?.[1]
  const close = tag ? `</${tag}>` : ends.find(([start]) => start.test(html))?.[1]
  return !close || html.toLowerCase().includes(close.toLowerCase()) ? html : `${html}\n${close}`
}

/** A page's Markdown as it was read, and as it is after changes to its document. */
export class Source {
  readonly doc: Node
  private readonly text: string
  private readonly parts: Parts
  private readonly style: Style = {}
  /** The labels each part defines, for the few that do. */
  private readonly defines = new Map<number, string[]>()

  constructor(source: string) {
    this.text = source
    // The parser doesn't count a byte order mark.
    const from = source.startsWith('\uFEFF') ? 1 : 0
    const body = source.slice(from)
    const tree = parseTree(body)
    const nodes = new Reader(body, tree).blocks(tree.children)
    this.doc = n.doc.create(null, nodes.length ? nodes : n.paragraph.create())
    this.parts = partsOf(body, nodes, tree.children.map(offset), 0, body.length)
    this.parts.gaps[0] = source.slice(0, from) + (this.parts.gaps[0] ?? '')
    tree.children.forEach((child, index) => {
      const defined = [...targetsOf(child).keys()]
      if (defined.length) this.defines.set(index, defined)
      if (child.type === 'list') {
        const end = child.position!.end.offset!
        inner.set(nodes[index], partsOf(body, childrenOf(nodes[index]), child.children.map(offset), lineStart(body, offset(child)), end))
      } else if (child.type === 'table') {
        const width = child.children[0].children.length
        if (child.children.some((row) => row.children.length > width)) return
        const lines = body.slice(lineStart(body, offset(child))).split(LINE_BREAK, child.children.length + 1)
        const [head, delimiter, ...rows] = lines.map((line) => line.trimEnd())
        inner.set(nodes[index], { nodes: childrenOf(nodes[index]), texts: [head, ...rows], gaps: [], tail: '', delimiter })
      }
    })
    this.findStyle(tree, body)
  }

  /** Bold, italics and dividers are written as the page's first ones. */
  private findStyle(node: Nodes, source: string) {
    const char = source[offset(node)]
    if (node.type === 'emphasis' && (char === '*' || char === '_')) this.style.emphasis ??= char
    if (node.type === 'strong' && (char === '*' || char === '_')) this.style.strong ??= char
    if (node.type === 'thematicBreak' && (char === '*' || char === '_' || char === '-')) this.style.rule ??= char
    if ('children' in node) for (const child of node.children) this.findStyle(child, source)
  }

  /** The Markdown of the page's document after changes. */
  write(doc: Node): string {
    const { parts, style } = this
    const nodes = childrenOf(doc).filter((node) => !isBlank(node))
    if (!nodes.length && !parts.nodes.length) return this.text
    const origins = originsOf(nodes, parts.nodes)
    let targets: Set<string> | undefined
    const hasTarget = (identifier: string) => (targets ??= definedIn(doc)).has(identifier)
    const writer = new Writer(style, hasTarget)
    const kept = new Set(origins.map((origin) => (origin?.same ? origin.index : -1)))
    const undefinedNow = [...this.defines].flatMap(([index, defined]) => (kept.has(index) ? [] : defined)).filter((label) => !hasTarget(label))
    let out = ''
    /** The list marker the last block has, which the next can't have too. */
    let marker: string | null = null
    let before: { text: string; kept: boolean } | null = null
    nodes.forEach((node, at) => {
      const origin = origins[at]
      const last = at === nodes.length - 1
      const follows = origin !== null && (at ? origins[at - 1]?.index === origin.index - 1 : origin.index === 0)
      let own = isList(node) ? markerOf(node) : null
      if (own && own === marker) own = other(own)
      let text = origin?.same ? parts.texts[origin.index] : null
      if (text !== null) {
        const usable =
          // Indented, it could become part of another list than it was after.
          (!/^[ \t]/.test(text) || (follows && (before?.kept ?? true))) &&
          (own === null || own === markerOf(node)) &&
          !(undefinedNow.length && refersTo(node, undefinedNow)) &&
          // A fence left open at the end of the page.
          (last || node.type !== n.code_block || origin!.index < parts.nodes.length - 1)
        if (!usable) text = null
      }
      const asItWas = text !== null
      if (text === null) {
        const old = origin ? parts.nodes[origin.index] : null
        text = this.lineEnds(
          own
            ? this.list(writer, node, old?.type === node.type && markerOf(old) === own ? old : null, own)
            : node.type === n.table
              ? table(writer, node, old)
              : writer.block(node),
        )
      }
      if (!last && node.type === n.raw_block) text = closed(text)
      out += this.gap(follows ? origin!.index : null, before, asItWas) + text
      before = { text, kept: asItWas }
      marker = own
    })
    const end = origins[origins.length - 1]?.index === parts.nodes.length - 1
    // Spaces the last line ended with aren't its text's any more.
    const tail = before && !(before as { kept: boolean }).kept ? parts.tail.replace(/^[ \t]+/, '') : parts.tail
    return out + (end ? tail : /[\r\n]$/.test(this.text) ? this.lineEnds('\n') : '')
  }

  /** What goes before a block: what was there, when it still separates the two. */
  private gap(index: number | null, before: { text: string; kept: boolean } | null, kept: boolean): string {
    if (!before) return index === 0 ? this.parts.gaps[0] : this.text.startsWith('\uFEFF') ? '\uFEFF' : ''
    const gap = index === null ? '' : this.parts.gaps[index]
    const usable = (kept && before.kept) || /\n[ \t]*\r?\n/.test(gap) || /^#{1,6}([ \t]|$)/.test(before.text)
    return gap && usable ? gap : this.lineEnds('\n\n')
  }

  private lineEnds(text: string) {
    return this.text.includes('\r\n') ? text.replace(/\n/g, '\r\n') : text
  }

  /** A list, with the items that didn't change as they were. */
  private list(writer: Writer, list: Node, old: Node | null, marker: string): string {
    const { start = 0, same = false, spread } = list.attrs
    const items = childrenOf(list)
    const parts = old && inner.get(old)
    const origins = parts ? originsOf(items, parts.nodes) : null
    let out = ''
    let keptBefore = true
    items.forEach((item, at) => {
      const origin = origins?.[at]
      const follows = origin && (at ? origins![at - 1]?.index === origin.index - 1 : origin.index === 0)
      const number = same ? start : start + at
      let text = origin?.same ? parts!.texts[origin.index] : null
      if (text !== null && /^[ \t]/.test(text) && !(follows && keptBefore)) text = null
      if (text !== null && list.type === n.ordered_list) {
        const digits = /\d+/.exec(text)![0]
        if (Number(digits) !== number) text = digits.length === String(number).length ? text.replace(digits, String(number)) : null
      }
      const kept = text !== null
      text ??= writer.item(list, item, number, marker).replace(/\r?\n/g, '\n')
      if (at) out += follows && kept && keptBefore ? parts!.gaps[origin.index] : spread ? '\n\n' : '\n'
      out += text
      keptBefore = kept
    })
    return out.replace(/\r\n/g, '\n')
  }
}

const lineStart = (source: string, at: number) => Math.max(source.lastIndexOf('\n', at - 1), source.lastIndexOf('\r', at - 1)) + 1

/** A table, with the rows that didn't change as they were. */
function table(writer: Writer, node: Node, old: Node | null): string {
  const parts = old && inner.get(old)
  const rows = childrenOf(node)
  const origins = parts ? originsOf(rows, parts.nodes) : null
  const texts = rows.map((row, at) => (origins?.[at]?.same ? parts!.texts[origins[at].index] : writer.row(row)))
  const align = (of: Node): Align[] => childrenOf(of.firstChild!).map((cell) => cell.attrs.align)
  const now = align(node)
  const delimiter = parts?.delimiter && align(old!).join() === now.join() ? parts.delimiter : delimiterRow(now)
  return [texts[0], delimiter, ...texts.slice(1)].join('\n')
}

/** Whether a block has a link or image by one of these labels. */
function refersTo(block: Node, labels: string[]): boolean {
  let found = false
  block.descendants((node) => {
    const refs = [node.attrs.ref, ...node.marks.map((mark) => mark.attrs.ref)]
    if (refs.some((ref) => ref && labels.includes(ref.identifier))) found = true
    return !found
  })
  return found
}

/** The labels defined in a document, as references name them. */
function definedIn(doc: Node): Set<string> {
  const found = new Set<string>()
  doc.descendants((node) => {
    if (node.type === n.raw_block) for (const identifier of targetsOf(parseTree(node.textContent)).keys()) found.add(identifier)
    return !node.isTextblock
  })
  return found
}

/** A selection's Markdown, for the clipboard. */
export function writeFragment(content: Fragment): string {
  const blocks: Node[] = []
  content.forEach((node) => blocks.push(node))
  // Parts of a list or a table, copied without it.
  const type = blocks[0]?.type
  const doc =
    type === n.list_item
      ? n.doc.create(null, n.bullet_list.create(null, blocks))
      : type === n.table_row
        ? n.doc.create(null, n.table.create(null, blocks))
        : n.doc.create(null, blocks)
  return new Source('').write(doc)
}
