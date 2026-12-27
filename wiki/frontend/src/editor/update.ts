import { Fragment, Slice, type Node } from 'prosemirror-model'
import type { EditorState, Transaction } from 'prosemirror-state'
import { childrenOf, originsOf } from './markdown'

/**
 * Makes the document `next` by replacing only what's different, so the cursor stays where it is in
 * the rest. Undo leaves it: it's someone else's change.
 */
export function updateTo(state: EditorState, next: Node): Transaction {
  const tr = state.tr
  const old = childrenOf(state.doc)
  const nodes = childrenOf(next)
  const origins = originsOf(nodes, [...old])
  // From the end, so the positions before it stay right.
  let oldEnd = old.length
  let oldPos = state.doc.content.size
  let end = nodes.length
  for (let at = nodes.length - 1; at >= -1; at--) {
    const origin = at < 0 ? { index: -1, same: true } : origins[at]
    if (!origin?.same) continue
    // What's between this block, which stays, and the next one that does.
    const before = Fragment.from(old.slice(origin.index + 1, oldEnd))
    const after = Fragment.from(nodes.slice(at + 1, end))
    const from = oldPos - before.size
    const start = before.findDiffStart(after)
    if (start !== null) {
      let { a, b } = before.findDiffEnd(after)!
      const overlap = start - Math.min(a, b)
      if (overlap > 0) {
        a += overlap
        b += overlap
      }
      tr.replace(from + start, from + a, next.type.create(null, after).slice(start, b))
    }
    oldEnd = origin.index
    end = at
    oldPos = from - (at < 0 ? 0 : old[origin.index].nodeSize)
  }
  // Unless the ends of a change don't fit together.
  const exact = tr.doc.content.eq(next.content) ? tr : state.tr.replace(0, state.doc.content.size, new Slice(next.content, 0, 0))
  return exact.setMeta('addToHistory', false)
}
