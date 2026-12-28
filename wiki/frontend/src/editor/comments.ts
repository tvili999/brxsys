import { Plugin, PluginKey, type EditorState, type Transaction } from 'prosemirror-state'
import { Decoration, DecorationSet, type EditorView } from 'prosemirror-view'
import type { Range } from '../comments/anchor'

/**
 * Where the threads' texts are while the page is open. The marks on them are only drawn over the
 * document: they're never in it, so neither in its Markdown.
 */

/** A thread by its id, or the one being started. */
export type ThreadKey = number | 'new'

type Marks = {
  /** Null for a thread whose text isn't in the page. */
  ranges: ReadonlyMap<ThreadKey, Range | null>
  active: ThreadKey | null
  drawn: DecorationSet
  /** The documents before the last changes, and where the texts were in them. */
  past: readonly { doc: EditorState['doc']; ranges: Marks['ranges'] }[]
}

/** How many changes back an undo finds the texts as they were. */
const PAST = 1000

type Change = {
  set?: Iterable<[ThreadKey, Range | null]>
  /** Threads that aren't there any more. */
  drop?: ThreadKey[]
  active?: ThreadKey | null
}

const key = new PluginKey<Marks>('comments')

/** Text typed at the ends of a range isn't in it. */
function mapped(range: Range | null, tr: Transaction): Range | null {
  if (!range) return null
  const from = tr.mapping.map(range.from, 1)
  const to = tr.mapping.map(range.to, -1)
  return from < to ? { from, to } : null
}

function draw(doc: EditorState['doc'], ranges: Marks['ranges'], active: ThreadKey | null): DecorationSet {
  const found: Decoration[] = []
  for (const [thread, range] of ranges) {
    if (range) found.push(Decoration.inline(range.from, range.to, { class: thread === active ? 'wk-commented wk-commented--active' : 'wk-commented' }))
  }
  return DecorationSet.create(doc, found)
}

export const comments = new Plugin<Marks>({
  key,
  state: {
    init: () => ({ ranges: new Map(), active: null, drawn: DecorationSet.empty, past: [] }),
    apply(tr, old) {
      const change = tr.getMeta(key) as Change | undefined
      if (!change && !tr.docChanged) return old
      const ranges = new Map(old.ranges)
      if (tr.docChanged) for (const [thread, range] of ranges) ranges.set(thread, mapped(range, tr))
      // What undo puts back at the end of a range was in it before, which the mapping can't tell.
      const before = tr.getMeta('history$') && old.past.findLast(({ doc }) => doc.content.size === tr.doc.content.size && doc.eq(tr.doc))
      if (before) for (const [thread, range] of before.ranges) if (range && ranges.has(thread)) ranges.set(thread, range)
      for (const [thread, range] of change?.set ?? []) ranges.set(thread, range)
      for (const thread of change?.drop ?? []) ranges.delete(thread)
      const active = change?.active === undefined ? old.active : change.active
      const past = tr.docChanged ? [...old.past.slice(1 - PAST), { doc: tr.before, ranges: old.ranges }] : old.past
      return { ranges, active, drawn: draw(tr.doc, ranges, active), past }
    },
  },
  props: {
    decorations: (state) => key.getState(state)?.drawn,
  },
})

export const rangesIn = (state: EditorState) => key.getState(state)!.ranges

export const changeMarks = (view: EditorView, change: Change) => view.dispatch(view.state.tr.setMeta(key, change))

/** The threads on a place in the text, the one on the least text first. */
export function threadsAt(state: EditorState, pos: number): ThreadKey[] {
  const on: { thread: ThreadKey; size: number }[] = []
  for (const [thread, range] of rangesIn(state)) {
    if (range && range.from <= pos && pos <= range.to) on.push({ thread, size: range.to - range.from })
  }
  return on.sort((a, b) => a.size - b.size).map(({ thread }) => thread)
}

/** The thread a click on the text is for: with several on it, the next one each time. */
export function pickThread(state: EditorState, pos: number, active: ThreadKey | null): ThreadKey | null {
  const on = threadsAt(state, pos)
  return on.length ? on[(active === null ? 0 : on.indexOf(active) + 1) % on.length] : null
}

/** Where a place in the text is on the screen, from the top; for hidden text (a diagram's source), what's shown for it. */
export function topAt(view: EditorView, pos: number): number {
  const { node } = view.domAtPos(pos, 1)
  let element = node instanceof Element ? node : node.parentElement
  if (element?.getClientRects().length) return view.coordsAtPos(pos, 1).top
  while (element && !element.getClientRects().length) element = element.parentElement
  return (element ?? view.dom).getBoundingClientRect().top
}
