import { baseKeymap } from 'prosemirror-commands'
import { dropCursor } from 'prosemirror-dropcursor'
import { gapCursor } from 'prosemirror-gapcursor'
import { history, redo, undo } from 'prosemirror-history'
import { InputRule, inputRules, textblockTypeInputRule, undoInputRule, wrappingInputRule } from 'prosemirror-inputrules'
import { keymap } from 'prosemirror-keymap'
import type { MarkType, Node } from 'prosemirror-model'
import { Plugin, TextSelection, type Command } from 'prosemirror-state'
import { tableEditing } from 'prosemirror-tables'
import { Decoration, DecorationSet } from 'prosemirror-view'
import { linkedPage } from '../links'
import type { Tree } from '../tree'
import { arrow, backToText, breakLine, enter, indent, linkAt, linkBefore, makeList, makeQuote, outdent, setLevel, tidyTables, toggle } from './commands'
import { comments } from './comments'
import { isList, schema } from './schema'
import { uploads } from './uploads'

const n = schema.nodes
const m = schema.marks

/** Text between two markers, e.g. `**`, typed: the second one ends it. */
function markRule(marker: string, type: MarkType): InputRule {
  const char = marker[0]
  const mark = marker.replace(/[*]/g, '\\*')
  const not = char === '*' ? '\\*' : char
  // `_` within a word is only that; code can have spaces at its ends.
  const before = char === '_' ? `[^\\p{L}\\p{N}_]` : `[^${not}\\\\]`
  const inner = char === '`' ? `[^\`]+` : `[^${not}\\s]|[^${not}\\s][^${not}]*[^${not}\\s]`
  return new InputRule(new RegExp(`(^|${before})${mark}(${inner})${mark}$`, 'u'), (state, match, start, end) => {
    const from = start + match[1].length
    const to = from + marker.length + match[2].length
    if (state.doc.rangeHasMark(from, end, m.code)) return null
    return state.tr
      .delete(to, end)
      .delete(from, from + marker.length)
      .addMark(from, from + match[2].length, type.create())
      .removeStoredMark(type)
  })
}

const rules = inputRules({
  rules: [
    textblockTypeInputRule(/^(#{1,6})\s$/, n.heading, (match) => ({ level: match[1].length })),
    textblockTypeInputRule(/^```([\w+#.-]*)\s$/, n.code_block, (match) => ({ lang: match[1] })),
    wrappingInputRule(/^\s*>\s$/, n.blockquote),
    wrappingInputRule(/^\s*([-+*])\s$/, n.bullet_list),
    wrappingInputRule(
      /^(\d{1,9})([.)])\s$/,
      n.ordered_list,
      (match) => ({ start: Number(match[1]), marker: match[2] }),
      (match, node) => node.childCount + node.attrs.start === Number(match[1]),
    ),
    // A task: `[ ] ` in an item, or `[] ` and the like anywhere.
    new InputRule(/^\[([ xX]?)\]\s$/, (state, match, start, end) => {
      const { $from } = state.selection
      const checked = match[1].toLowerCase() === 'x'
      const tr = state.tr.delete(start, end)
      const item = $from.depth > 1 ? $from.node($from.depth - 1) : null
      if (item?.type === n.list_item) return $from.index($from.depth - 1) ? null : tr.setNodeAttribute($from.before($from.depth - 1), 'checked', checked)
      if ($from.parent.type !== n.paragraph) return null
      let made: typeof tr | null = null
      makeList(n.bullet_list, checked)(state.apply(tr), (wrap) => (made = wrap))
      if (!made) return null
      for (const step of (made as typeof tr).steps) tr.step(step)
      return tr
    }),
    new InputRule(/^(?:---|\*\*\*|___)$/, (state, _match, start) => {
      const $start = state.doc.resolve(start)
      if ($start.parent.type !== n.paragraph || !$start.node(-1).canReplaceWith($start.index(-1), $start.indexAfter(-1), n.horizontal_rule)) return null
      const at = $start.before()
      const tr = state.tr.replaceWith(at, $start.after(), [n.horizontal_rule.create(), n.paragraph.create()])
      return tr.setSelection(TextSelection.create(tr.doc, at + 2))
    }),
    new InputRule(/!\[([^\]]*)\]\(([^\s()]+)\)$/, (state, match, start, end) =>
      state.tr.replaceWith(start, end, n.image.create({ src: match[2], alt: match[1] })),
    ),
    new InputRule(/(?<!!)\[([^[\]]+)\]\(([^\s()]+)\)$/, (state, match, start, end) => {
      const mark = m.link.create({ href: match[2] })
      return state.tr.replaceWith(start, end, schema.text(match[1], mark.addToSet(state.selection.$from.marks()))).removeStoredMark(m.link)
    }),
    markRule('**', m.strong),
    markRule('__', m.strong),
    markRule('*', m.em),
    markRule('_', m.em),
    markRule('~~', m.strike),
    markRule('`', m.code),
    new InputRule(/\S\s$/, (state, match, _start, end) => {
      const tr = linkBefore(state.tr, end)
      return tr.docChanged ? tr.insertText(match[0].slice(-1), end) : null
    }),
  ],
})

export type KeyActions = {
  /** Mod-K with text selected or in a link: its address. Else the key is the search window's. */
  link: () => void
  /** Alt-F10: into the toolbar, as other editors have it. */
  toolbar: () => boolean
  /** Mod-Alt-M: a comment on the selected text, or the one the cursor is in. */
  comment: () => void
}

/** Tab indents and goes through cells. After Escape, it leaves the text, as everywhere else. */
function tabs(): Plugin {
  let leaving = false
  return new Plugin({
    props: {
      handleKeyDown(view, event) {
        if (event.key === 'Escape') leaving = true
        else if (event.key === 'Tab') {
          if (leaving || event.ctrlKey || event.metaKey || event.altKey) return false
          return (event.shiftKey ? outdent : indent)(view.state, view.dispatch, view)
        } else if (event.key !== 'Shift') leaving = false
        return false
      },
      handleDOMEvents: {
        blur: () => {
          leaving = false
        },
      },
    },
  })
}

/** Marks what CSS can't tell: the empty page, and the block the cursor is in. */
const states = new Plugin({
  props: {
    decorations({ doc, selection }) {
      const { $from } = selection
      const marks: Decoration[] = []
      const only = doc.childCount === 1 && doc.firstChild!.type === n.paragraph && !doc.firstChild!.content.size
      if (only) marks.push(Decoration.node(0, doc.content.size, { class: 'wk-placeholder', 'data-placeholder': 'Write something…' }))
      if ($from.parent.type === n.code_block) marks.push(Decoration.node($from.before(), $from.after(), { class: 'wk-active' }))
      return DecorationSet.create(doc, marks)
    },
  },
})

/** Links to pages that are gone, and those that are only an address, shown as the page's title. */
export function pageLinks(tree: () => Tree | null): Plugin {
  let last: { doc: Node; tree: Tree | null; set: DecorationSet } | null = null
  return new Plugin({
    props: {
      decorations({ doc }) {
        const pages = tree()
        if (last?.doc === doc && last.tree === pages) return last.set
        const found: Decoration[] = []
        doc.descendants((node, pos) => {
          const href = m.link.isInSet(node.marks)?.attrs.href as string | undefined
          const page = pages && linkedPage(href)
          if (!pages || page === null) return
          const title = pages.get(page)?.title
          if (title === undefined) found.push(Decoration.inline(pos, pos + node.nodeSize, { class: 'wk-link--gone', title: 'This page was deleted' }))
          else if (node.text === href) found.push(Decoration.inline(pos, pos + node.nodeSize, { class: 'wk-link--titled', 'data-title': title }))
        })
        last = { doc, tree: pages, set: DecorationSet.create(doc, found) }
        return last.set
      },
    },
  })
}

const tables = new Plugin({
  appendTransaction: (transactions, _old, state) => (transactions.some((tr) => tr.docChanged) ? tidyTables(state) : null),
})

/** Lists of one kind that come to touch are one: in Markdown they'd need different markers. */
const joinLists = new Plugin({
  appendTransaction(transactions, old, state) {
    if (!transactions.some((tr) => tr.docChanged && !tr.getMeta('history$') && tr.getMeta('addToHistory') !== false)) return null
    const start = old.doc.content.findDiffStart(state.doc.content)
    if (start === null) return null
    const $at = state.doc.resolve(Math.min(start, state.doc.content.size))
    // Around where the change was, on every level.
    for (let depth = $at.depth; depth >= 0; depth--) {
      const parent = $at.node(depth)
      for (const index of [$at.index(depth), $at.index(depth) + 1]) {
        if (index < 1 || index >= parent.childCount) continue
        const [before, after] = [parent.child(index - 1), parent.child(index)]
        if (!isList(before) || before.type !== after.type) continue
        // Two that were already apart in the page stay so.
        if (before.attrs.marker !== null && after.attrs.marker !== null && before.attrs.marker !== after.attrs.marker) continue
        return state.tr.join($at.posAtIndex(index, depth))
      }
    }
    return null
  },
})

const run =
  (command: Command): Command =>
  (state, dispatch, view) => {
    command(state, dispatch, view)
    return true
  }

export const plugins = (tree: () => Tree | null, actions: KeyActions) => [
  rules,
  uploads,
  tabs(),
  keymap({
    Enter: enter,
    'Shift-Enter': breakLine,
    'Mod-Enter': breakLine,
    Backspace: (state, dispatch, view) => undoInputRule(state, dispatch) || backToText(state, dispatch, view),
    'Mod-z': undo,
    'Mod-y': redo,
    'Shift-Mod-z': redo,
    // Also where they can't do anything, so the browser doesn't do its own.
    'Mod-b': run(toggle.strong),
    'Mod-i': run(toggle.em),
    'Mod-e': run(toggle.code),
    'Mod-Shift-s': run(toggle.strike),
    'Mod-Shift-x': run(toggle.strike),
    'Mod-Shift-7': makeList(n.ordered_list),
    'Mod-Shift-8': makeList(n.bullet_list),
    'Mod-Shift-9': makeList(n.bullet_list, false),
    'Mod-Shift-b': makeQuote,
    ...Object.fromEntries([0, 1, 2, 3, 4, 5, 6].map((level) => [`Mod-Alt-${level}`, setLevel(level)])),
    'Mod-k': (state) => {
      if (state.selection.empty && !linkAt(state)) return false
      actions.link()
      return true
    },
    'Mod-Alt-m': () => (actions.comment(), true),
    'Alt-F10': () => actions.toolbar(),
    ArrowUp: arrow('up'),
    ArrowDown: arrow('down'),
    ArrowLeft: arrow('left'),
    ArrowRight: arrow('right'),
  }),
  keymap(baseKeymap),
  history(),
  gapCursor(),
  dropCursor({ class: 'wk-drop-cursor', width: 2, color: false }),
  joinLists,
  tables,
  tableEditing({ allowTableNodeSelection: true }),
  states,
  comments,
  pageLinks(tree),
]
