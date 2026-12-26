import { history, redo, undo } from 'prosemirror-history'
import { EditorState, type Transaction } from 'prosemirror-state'
import type { EditorView } from 'prosemirror-view'
import { expect, it } from 'vitest'
import { changeMarks, comments, pickThread, rangesIn, threadsAt } from './comments'
import { Source } from './markdown'

/** A page with threads on some of its texts, by the order they're given in. */
function page(markdown: string, ...texts: string[]) {
  const source = new Source(markdown)
  let state = EditorState.create({ doc: source.doc, plugins: [history(), comments] })
  const view = {
    get state() {
      return state
    },
    dispatch: (tr: Transaction) => (state = state.apply(tr)),
  } as unknown as EditorView
  const all = state.doc.textContent
  // One paragraph: the text starts at 1.
  changeMarks(view, { set: texts.map((text, index) => [index, { from: 1 + all.indexOf(text), to: 1 + all.indexOf(text) + text.length }]) })
  const on = (thread: number) => {
    const range = rangesIn(state).get(thread)
    return range && state.doc.textBetween(range.from, range.to)
  }
  return { source, view, on }
}

it('carries the threads through what is typed', () => {
  const { view, on } = page('The dev client reads the labels.', 'client reads')
  view.dispatch(view.state.tr.insertText('New: ', 1))
  view.dispatch(view.state.tr.insertText('X', rangesIn(view.state).get(0)!.from))
  view.dispatch(view.state.tr.insertText('Y', rangesIn(view.state).get(0)!.to))
  expect(on(0)).toBe('client reads')
  view.dispatch(view.state.tr.insertText(' only', rangesIn(view.state).get(0)!.from + 6))
  expect(on(0)).toBe('client only reads')
  const { from, to } = rangesIn(view.state).get(0)!
  view.dispatch(view.state.tr.delete(from - 1, to + 1))
  expect(on(0)).toBeNull()
})

it('has all of the text again when a change of it is undone', () => {
  const { view, on } = page('one two three four five', 'two three', 'three four', 'three')
  const { from, to } = rangesIn(view.state).get(2)!
  view.dispatch(view.state.tr.delete(to - 1, to))
  view.dispatch(view.state.tr.delete(to - 2, to - 1))
  expect([on(0), on(1), on(2)]).toEqual(['two thr', 'thr four', 'thr'])
  undo(view.state, view.dispatch)
  expect([on(0), on(1), on(2)]).toEqual(['two three', 'three four', 'three'])
  redo(view.state, view.dispatch)
  expect(on(2)).toBe('thr')
  undo(view.state, view.dispatch)
  view.dispatch(view.state.tr.delete(from - 1, to + 1))
  expect(on(2)).toBeNull()
  undo(view.state, view.dispatch)
  expect(on(2)).toBe('three')
})

it('never changes the Markdown', () => {
  const markdown = 'The *dev*   client reads\nthe __labels__.'
  const { source, view } = page(markdown, 'client', 'dev')
  changeMarks(view, { active: 1 })
  expect(source.write(view.state.doc)).toBe(markdown)
})

it('picks one of several threads on a text, the shortest first, and then the next', () => {
  const { view } = page('one two three', 'one two three', 'two', 'two three')
  expect(threadsAt(view.state, 6)).toEqual([1, 2, 0])
  expect(pickThread(view.state, 6, null)).toBe(1)
  expect(pickThread(view.state, 6, 1)).toBe(2)
  expect(pickThread(view.state, 6, 0)).toBe(1)
  expect(threadsAt(view.state, 2)).toEqual([0])
  changeMarks(view, { drop: [0] })
  expect(pickThread(view.state, 2, null)).toBeNull()
})
