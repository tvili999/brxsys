import { chainCommands, exitCode, setBlockType, splitBlock, toggleMark, wrapIn } from 'prosemirror-commands'
import { Fragment, type Node, type NodeType } from 'prosemirror-model'
import { liftListItem, sinkListItem, splitListItem, wrapInList } from 'prosemirror-schema-list'
import { NodeSelection, Selection, TextSelection, type Command, type EditorState, type Transaction } from 'prosemirror-state'
import { addRowAfter, goToNextCell, isInTable, selectedRect } from 'prosemirror-tables'
import type { EditorView } from 'prosemirror-view'
import { addressHref } from './markdown'
import { isMermaid, schema, type Align, type LinkAttrs } from './schema'

const n = schema.nodes
const m = schema.marks

export const toggle = {
  strong: toggleMark(m.strong),
  em: toggleMark(m.em),
  strike: toggleMark(m.strike),
  code: toggleMark(m.code),
}

/** The depth of the closest list item around the selection's start, or null. */
function itemDepth(state: EditorState): number | null {
  const { $from } = state.selection
  for (let depth = $from.depth; depth > 0; depth--) if ($from.node(depth).type === n.list_item) return depth
  return null
}

/** The text style: 0 is text, the others are headings. */
export const setLevel = (level: number): Command => (level ? setBlockType(n.heading, { level }) : setBlockType(n.paragraph))

/** The style of the selected text, null where there's another (code) or more than one. */
export function levelOf(state: EditorState): number | null {
  const levels = new Set<number | null>()
  const { from, to } = state.selection
  state.doc.nodesBetween(from, to, (node) => {
    if (!node.isTextblock) return true
    levels.add(node.type === n.heading ? (node.attrs.level as number) : node.type === n.paragraph ? 0 : null)
    return false
  })
  return levels.size === 1 ? [...levels][0] : null
}

export const isMarked = (state: EditorState, name: keyof typeof toggle) => {
  const { from, to, empty, $from } = state.selection
  return empty ? !!m[name].isInSet(state.storedMarks ?? $from.marks()) : state.doc.rangeHasMark(from, to, m[name])
}

/**
 * Makes the selected blocks a list, or turns the list they're in into this kind. `checked` is null
 * for one without checkboxes.
 */
export function makeList(type: NodeType, checked: boolean | null = null): Command {
  return (state, dispatch, view) => {
    const depth = itemDepth(state)
    if (depth === null) {
      return wrapInList(type)(state, dispatch && ((tr) => {
        const { from, to } = tr.selection
        tr.doc.nodesBetween(from, to, (node, pos) => {
          if (node.type === n.list_item && checked !== null) tr.setNodeAttribute(pos, 'checked', checked)
        })
        dispatch(tr)
      }), view)
    }
    if (!dispatch) return true
    const { $from } = state.selection
    const list = $from.node(depth - 1)
    const pos = $from.before(depth - 1)
    const tr = state.tr
    if (list.type !== type) tr.setNodeMarkup(pos, type, { spread: list.attrs.spread })
    list.forEach((item, offset) => {
      if ((item.attrs.checked === null) !== (checked === null)) tr.setNodeAttribute(pos + 1 + offset, 'checked', checked)
    })
    dispatch(tr)
    return true
  }
}

export const makeQuote = wrapIn(n.blockquote)

/** Puts a block in the place of an empty line, or after the block the cursor is in. */
export function insertBlock(node: Node): Command {
  return (state, dispatch) => {
    if (!dispatch) return true
    const { $from } = state.selection
    const tr = state.tr
    // Not within a table's cell, which takes only text.
    let depth = $from.depth
    for (let d = $from.depth; d > 0; d--) if ($from.node(d).type === n.table) depth = d
    const empty = depth === $from.depth && $from.parent.type === n.paragraph && !$from.parent.content.size
    const at = depth ? (empty ? $from.before(depth) : $from.after(depth)) : $from.pos
    if (empty) tr.replaceWith(at, $from.after(depth), node)
    else tr.insert(at, node)
    const after = at + node.nodeSize
    if (node.isAtom) {
      const next = tr.doc.resolve(after).nodeAfter
      if (!next?.isTextblock) tr.insert(after, n.paragraph.create())
      tr.setSelection(TextSelection.near(tr.doc.resolve(after + 1)))
    } else tr.setSelection(TextSelection.near(tr.doc.resolve(at + 1)))
    dispatch(tr.scrollIntoView())
    return true
  }
}

const cell = (type: NodeType, text = '') => type.create(null, n.paragraph.create(null, text ? schema.text(text) : null))

export function newTable(head: string[], rows: number): Node {
  return n.table.create(null, [
    n.table_row.create(null, head.map((text) => cell(n.table_header, text))),
    ...Array.from({ length: rows }, () => n.table_row.create(null, head.map(() => cell(n.table_cell)))),
  ])
}

/** Lines up the selected columns of a table. */
export function alignColumns(align: Align): Command {
  return (state, dispatch) => {
    if (!isInTable(state)) return false
    if (!dispatch) return true
    const { map, tableStart, left, right } = selectedRect(state)
    const tr = state.tr
    // The other rows follow the first one (see `tidyTables`).
    for (let column = left; column < right; column++) tr.setNodeAttribute(tableStart + map.map[column], 'align', align)
    dispatch(tr)
    return true
  }
}

export function alignOf(state: EditorState): Align {
  const { table, map, left } = selectedRect(state)
  return table.nodeAt(map.map[left])?.attrs.align ?? null
}

/**
 * Tables as Markdown has them: the first row, and only that, is the heading, a column is lined up
 * the same all the way, and no cell is wider or higher than one.
 */
export function tidyTables(state: EditorState): Transaction | null {
  const tr = state.tr
  state.doc.descendants((table, pos) => {
    if (table.type !== n.table) return !table.isTextblock
    const aligns: Align[] = []
    table.forEach((row, rowOffset, rowIndex) =>
      row.forEach((node, offset, column) => {
        if (!rowIndex) aligns.push(node.attrs.align)
        const type = rowIndex ? n.table_cell : n.table_header
        const align = aligns[column] ?? null
        const { colspan, rowspan } = node.attrs
        if (node.type === type && node.attrs.align === align && colspan === 1 && rowspan === 1) return
        const at = tr.mapping.map(pos + 1 + rowOffset + 1 + offset)
        tr.setNodeMarkup(at, type, { align })
        // Next to it, what a wide one stood for.
        for (let more = 1; more < colspan; more++) tr.insert(at + node.nodeSize, cell(type))
      }),
    )
    return false
  })
  return tr.docChanged ? tr : null
}

// Links

export type LinkRange = { from: number; to: number; attrs: LinkAttrs }

/** The link the cursor or the selection is in. */
export function linkAt(state: EditorState): LinkRange | null {
  const { $from, from, to } = state.selection
  if (!$from.parent.isTextblock) return null
  let found: LinkRange | null = null
  let run: LinkRange | null = null
  $from.parent.forEach((node, offset) => {
    const mark = m.link.isInSet(node.marks)
    const start = $from.start() + offset
    if (run && mark && mark.eq(m.link.create(run.attrs))) run.to = start + node.nodeSize
    else run = mark ? { from: start, to: start + node.nodeSize, attrs: mark.attrs as LinkAttrs } : null
    if (run && run.from <= from && run.to >= to) found = run
  })
  return found
}

/** Links the selection, the link the cursor is in, or `text` put at the cursor. */
export function setLink(href: string, text: string): Command {
  return (state, dispatch) => {
    if (!dispatch) return true
    const link = linkAt(state)
    const { from, to } = link ?? state.selection
    const mark = m.link.create({ href })
    const tr = state.tr
    if (from === to) tr.replaceWith(from, to, schema.text(text, mark.addToSet(state.selection.$from.marks())))
    else tr.removeMark(from, to, m.link).addMark(from, to, mark)
    const end = from === to ? from + text.length : to
    dispatch(tr.setSelection(Selection.near(tr.doc.resolve(end), -1)).removeStoredMark(m.link).scrollIntoView())
    return true
  }
}

export const unlink: Command = (state, dispatch) => {
  const { from, to } = linkAt(state) ?? state.selection
  dispatch?.(state.tr.removeMark(from, to, m.link))
  return true
}

/** The address right before `at`, which reads as a link once written, made one. */
export function linkBefore(tr: Transaction, at: number): Transaction {
  const $at = tr.doc.resolve(at)
  if (!$at.parent.inlineContent || $at.parent.type.spec.code) return tr
  const before = $at.parent.textBetween(0, $at.parentOffset, null, '\uFFFC')
  const typed = /[^\s(\uFFFC]+$/.exec(before)?.[0].replace(/[!"'),.:;?]+$/, '') ?? ''
  // It can follow a sign, as in `"https://…`.
  const word = /(?<![\p{L}\p{N}])(?:https?:\/\/|www\.).+$/iu.exec(typed)?.[0] ?? typed
  const href = word && addressHref(word)
  if (!href) return tr
  const from = $at.start() + before.lastIndexOf(word)
  const to = from + word.length
  if (tr.doc.rangeHasMark(from, to, m.link) || tr.doc.rangeHasMark(from, to, m.code)) return tr
  return tr.addMark(from, to, m.link.create({ href, bare: true })).removeStoredMark(m.link)
}

// Keys

/** At the very start of a block's text, with nothing selected. */
const atStart = (state: EditorState) => state.selection.empty && state.selection.$from.parentOffset === 0 && state.selection.$from.parent.isTextblock

/**
 * Backspace at the start of a heading or an empty code block makes it text, of a task an item without a checkbox,
 * and of an item text after the list. */
export const backToText: Command = (state, dispatch) => {
  if (!atStart(state)) return false
  const { $from } = state.selection
  const type = $from.parent.type
  if (type === n.heading || type === n.raw_block || type === n.code_block) {
    if (type !== n.heading && $from.parent.content.size) return false
    return setBlockType(n.paragraph)(state, dispatch)
  }
  const depth = itemDepth(state)
  if (depth === null || depth !== $from.depth - 1 || $from.index(depth)) return false
  if ($from.node(depth).attrs.checked === null) return liftListItem(n.list_item)(state, dispatch)
  dispatch?.(state.tr.setNodeAttribute($from.before(depth), 'checked', null))
  return true
}

/** Enter on a line that starts a code block or a table, as typed in Markdown. */
const startBlock: Command = (state, dispatch) => {
  const { $from, empty } = state.selection
  if (!empty || $from.parent.type !== n.paragraph || $from.parentOffset !== $from.parent.content.size || isInTable(state)) return false
  const text = $from.parent.textContent
  const fence = /^(?:`{3,}|~{3,})\s*([^\s`]*)$/.exec(text)
  const row = /^\|(.*[^\\])\|\s*$/.exec(text)
  if (!fence && !row) return false
  if (dispatch) {
    const node = fence ? n.code_block.create({ lang: fence[1] }) : newTable(row![1].split('|').map((title) => title.trim()), 1)
    const at = $from.before()
    const tr = state.tr.replaceWith(at, $from.after(), node)
    // Into the first empty cell, under the headings.
    const inside = fence ? at + 1 : at + 1 + node.firstChild!.nodeSize + 1
    dispatch(tr.setSelection(TextSelection.near(tr.doc.resolve(inside))).scrollIntoView())
  }
  return true
}

/** The row below in a table, or out of it after the last one. */
const nextRow: Command = (state, dispatch) => {
  if (!isInTable(state)) return false
  if (!dispatch) return true
  const { map, table, tableStart, top, left } = selectedRect(state)
  const tr = state.tr
  if (top + 1 < map.height) tr.setSelection(TextSelection.near(tr.doc.resolve(tableStart + map.positionAt(top + 1, left, table) + 1)))
  else {
    const end = tableStart + table.nodeSize - 1
    if (tr.doc.resolve(end).nodeAfter?.type !== n.paragraph) tr.insert(end, n.paragraph.create())
    tr.setSelection(TextSelection.create(tr.doc, end + 1))
  }
  dispatch(tr.scrollIntoView())
  return true
}

const splitItem: Command = (state, dispatch) => {
  const depth = itemDepth(state)
  // Within a quote or the like of an item, Enter goes on there.
  if (depth === null || depth !== state.selection.$from.depth - 1) return false
  const { checked, spread } = state.selection.$from.node(depth).attrs
  return splitListItem(n.list_item, { checked: checked === null ? null : false, spread })(state, dispatch)
}

/** After a link the cursor was at the end of, Enter first makes it one. */
const linkFirst: Command = (state, dispatch, view) => {
  if (!dispatch || !view || !state.selection.empty) return false
  const tr = linkBefore(state.tr, state.selection.from)
  if (tr.docChanged) dispatch(tr)
  return false
}

/** A line break within a paragraph. A heading has only one line, and code is left with this. */
export const breakLine: Command = (state, dispatch, view) => {
  const { $from } = state.selection
  if ($from.parent.type.spec.code) return exitCode(state, dispatch, view)
  if (!$from.parent.inlineContent) return false
  if ($from.parent.type === n.heading) return splitBlock(state, dispatch, view)
  dispatch?.(state.tr.replaceSelectionWith(n.hard_break.create()).scrollIntoView())
  return true
}

/**
 * Enter. Each command sees the state as the one before it left it: `chainCommands` alone would go
 * on with the one from before the address was linked.
 */
export const enter: Command = (state, dispatch, view) => {
  linkFirst(state, dispatch, view)
  return chainCommands(startBlock, nextRow, splitItem)(dispatch && view ? view.state : state, dispatch, view)
}

export const indent: Command = (state, dispatch, view) => {
  if (isInTable(state)) {
    if (goToNextCell(1)(state, dispatch)) return true
    if (!dispatch || !view) return true
    addRowAfter(state, dispatch)
    return goToNextCell(1)(view.state, dispatch)
  }
  if (state.selection.$from.parent.type.spec.code) {
    dispatch?.(state.tr.insertText('  ').scrollIntoView())
    return true
  }
  if (itemDepth(state) === null) return false
  sinkListItem(n.list_item)(state, dispatch)
  return true
}

export const outdent: Command = (state, dispatch) => {
  if (isInTable(state)) return goToNextCell(-1)(state, dispatch) || true
  const { $from, from, to } = state.selection
  if ($from.parent.type.spec.code) {
    // Up to two spaces off the start of the line.
    const line = $from.start() + $from.parent.textBetween(0, $from.parentOffset).lastIndexOf('\n') + 1
    const spaces = /^ {0,2}/.exec(state.doc.textBetween(line, $from.end()))![0].length
    if (spaces) dispatch?.(state.tr.delete(line, line + spaces))
    return true
  }
  return itemDepth(state) !== null && from <= to && liftListItem(n.list_item)(state, dispatch)
}

/**
 * The arrows, where the browser can't take them: into a diagram, whose source only shows with the
 * cursor in it, and past a block at the edge of the page that can't be left otherwise.
 */
export function arrow(key: 'up' | 'down' | 'left' | 'right'): Command {
  const back = key === 'up' || key === 'left'
  return (state, dispatch, view) => {
    const { selection } = state
    if (!view || (!selection.empty && !(selection instanceof NodeSelection))) return false
    const $at = back ? selection.$from : selection.$to
    if (selection instanceof TextSelection && !view.endOfTextblock(key)) return false
    // The outermost block that ends here.
    let depth = $at.depth
    while (depth > 1 && $at.index(depth - 1) === (back ? 0 : $at.node(depth - 1).childCount - 1)) depth--
    if (!depth) return false
    const next = back ? state.doc.resolve($at.before(depth)).nodeBefore : state.doc.resolve($at.after(depth)).nodeAfter
    const edge = back ? $at.before(depth) : $at.after(depth)
    const tr = state.tr
    if (next && isMermaid(next)) tr.setSelection(TextSelection.create(tr.doc, back ? edge - 1 : edge + 1))
    else if (!next && depth === 1 && !['paragraph', 'heading'].includes($at.node(1).type.name) && (key === 'up' || key === 'down')) {
      tr.insert(edge, n.paragraph.create()).setSelection(TextSelection.create(tr.doc, edge + 1))
    } else return false
    dispatch?.(tr.scrollIntoView())
    return true
  }
}

/** Goes on below the page's last block, on a new line unless that's an empty one. */
export function startBelow(view: EditorView) {
  const { doc, tr } = view.state
  const last = doc.lastChild!
  if (last.type !== n.paragraph && last.type !== n.heading) tr.insert(doc.content.size, n.paragraph.create())
  view.dispatch(tr.setSelection(TextSelection.atEnd(tr.doc)).scrollIntoView())
  view.focus()
}

/** Everything of a slice as one line of text, as a table's cell takes it. */
export function inOneLine(content: Fragment): Fragment {
  const line: Node[] = []
  const add = (nodes: Fragment) => {
    if (line.length && nodes.size) line.push(n.hard_break.create())
    nodes.forEach((node) => line.push(node))
  }
  const walk = (fragment: Fragment) =>
    fragment.forEach((node) => {
      if (node.isTextblock) {
        if (!node.type.spec.code) return add(node.content)
        for (const text of node.textContent.split('\n')) add(text ? Fragment.from(schema.text(text, [m.code.create()])) : Fragment.empty)
      } else if (node.isInline) line.push(node)
      else walk(node.content)
    })
  walk(content)
  return Fragment.from(line)
}

