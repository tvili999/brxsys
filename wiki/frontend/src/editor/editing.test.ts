import { chainCommands, liftEmptyBlock } from 'prosemirror-commands'
import { history, undo } from 'prosemirror-history'
import type { Node } from 'prosemirror-model'
import { EditorState, TextSelection, type Command } from 'prosemirror-state'
import { describe, expect, it } from 'vitest'
import { Tree } from '../tree'
import { alignColumns, backToText, enter, insertBlock, linkBefore, makeList, newTable, outdent, tidyTables } from './commands'
import { findPages, typedAddress } from './find'
import { Source } from './markdown'
import { copiedText, insertSlice, markdownSlice } from './paste'
import { schema } from './schema'
import { updateTo } from './update'

const n = schema.nodes

/** A page with the cursor at the `‸` in its Markdown. */
function at(markdown: string): EditorState {
  const { doc } = new Source(markdown)
  let cursor = 1
  doc.descendants((node, pos) => {
    if (node.isText && node.text!.includes('‸')) cursor = pos + node.text!.indexOf('‸')
  })
  const state = EditorState.create({ doc, plugins: [history()] })
  const tr = state.tr.delete(cursor, cursor + 1)
  return state.apply(tr.setSelection(TextSelection.create(tr.doc, cursor)).setMeta('addToHistory', false))
}

const write = (doc: Node) => new Source('').write(doc)
/** The page after commands, with the cursor's place. */
function after(markdown: string, ...commands: Command[]) {
  let state = at(markdown)
  for (const command of commands) command(state, (tr) => (state = state.apply(tr)))
  return write(state.apply(state.tr.insertText('‸')).doc)
}

describe('keys', () => {
  it('Enter goes on with a list, and ends it on an empty item', () => {
    expect(after('- a‸b', enter)).toBe('- a\n- ‸b')
    expect(after('- [x] a‸', enter)).toBe('- [x] a\n- [ ] ‸')
    expect(after('- a\n- ‸', chainCommands(enter, liftEmptyBlock))).toBe('- a\n\n‸')
  })

  it('Enter starts code and tables', () => {
    expect(after('\\`\\`\\`js‸', enter)).toBe('```js\n‸\n```')
    expect(after('\\| a | b |‸', enter)).toBe('| a | b |\n| --- | --- |\n| ‸ |  |')
  })

  it('Enter goes down a table and out of it', () => {
    expect(after('| a‸ |\n|---|\n| b |', enter)).toBe('| a |\n| --- |\n| ‸b |')
    expect(after('| a |\n|---|\n| b‸ |', enter)).toBe('| a |\n| --- |\n| b |\n\n‸')
  })

  it('Backspace at the start takes the format off, one step at a time', () => {
    expect(after('## ‸a', backToText)).toBe('‸a')
    expect(after('- [ ] ‸a', backToText)).toBe('- ‸a')
    expect(after('- x\n- ‸a', backToText)).toBe('- x\n\n‸a')
    expect(after('a‸', backToText)).toBe('a‸')
  })

  it('Shift-Tab moves an item out', () => {
    expect(after('- a\n  - ‸b', outdent)).toBe('- a\n- ‸b')
  })
})

it('turns blocks into lists and lists into others', () => {
  expect(after('a‸', makeList(n.bullet_list))).toBe('- a‸')
  expect(after('a‸', makeList(n.bullet_list, false))).toBe('- [ ] a‸')
  expect(after('- a‸\n- b', makeList(n.ordered_list))).toBe('1. a‸\n2. b')
  expect(after('- a‸\n- b', makeList(n.bullet_list, false))).toBe('- [ ] a‸\n- [ ] b')
  expect(after('- [x] a‸', makeList(n.bullet_list))).toBe('- a‸')
})

it('inserts blocks after the one with the cursor, never in a cell', () => {
  expect(after('a‸b', insertBlock(newTable(['', ''], 1)))).toBe('ab\n\n| ‸ |  |\n| --- | --- |\n|  |  |')
  expect(after('| a‸ |\n|---|', insertBlock(n.horizontal_rule.create()))).toBe('| a |\n| --- |\n\n---\n\n‸')
})

it('keeps tables as Markdown has them', () => {
  const cell = (text: string, attrs = {}) => n.table_cell.create(attrs, n.paragraph.create(null, schema.text(text)))
  const doc = n.doc.create(null, n.table.create(null, [n.table_row.create(null, cell('w', { colspan: 2 })), n.table_row.create(null, [cell('1'), cell('2')])]))
  expect(write(tidyTables(EditorState.create({ doc }))!.doc)).toBe('| w |  |\n| --- | --- |\n| 1 | 2 |')
  let state = at('| a‸ | b |\n|---|---|\n| 1 | 2 |')
  alignColumns('right')(state, (tr) => (state = state.apply(tr)))
  expect(write(state.doc)).toBe('| a | b |\n| --: | --- |\n| 1 | 2 |')
  expect(tidyTables(state)!.doc.firstChild!.child(1).firstChild!.attrs.align).toBe('right')
})

it('links an address that was typed', () => {
  const linked = (text: string) => {
    const state = at(`${text}‸`)
    const tr = linkBefore(state.tr.removeMark(0, state.doc.content.size, schema.marks.link), state.selection.from)
    const found: string[] = []
    tr.doc.descendants((node) => void node.marks.forEach((mark) => found.push(`${node.text} ${mark.attrs.href}`)))
    return found.join()
  }
  expect(linked('see https://example.com/a.')).toBe('https://example.com/a https://example.com/a')
  expect(linked('“https://example.com')).toBe('https://example.com https://example.com')
  expect(linked('www.example.com')).toBe('www.example.com http://www.example.com')
  expect(linked('me@example.com')).toBe('me@example.com mailto:me@example.com')
  for (const text of ['a.b', 'https://', '`https://example.com`']) expect(linked(text).replace(/.*undefined/, ''), text).toBe('')
})

describe('a paste', () => {
  const paste = (markdown: string, text: string) => {
    const state = at(markdown)
    const next = state.apply(insertSlice(state.tr, markdownSlice(text)))
    return write(next.apply(next.tr.insertText('‸')).doc)
  }

  it('of text goes on in the line, with its spaces', () => {
    expect(paste('a‸b', ' x **y** ')).toBe('a x **y** ‸b')
    expect(paste('a‸b', 'x\n\ny')).toBe('ax\n\ny‸b')
  })

  it('of Markdown keeps its structure', () => {
    expect(paste('a‸', '# H\n\n- x')).toBe('a\n\n# H\n\n- x‸')
    expect(paste('a‸b', '# H')).toBe('a\n\n# H\n\n‸b')
    expect(paste('- ‸', '# H\n\ntext')).toBe('- # H\n\n  text‸')
    expect(paste('- a\n- b‸', '- x\n- y')).toContain('- y‸')
    expect(paste('‸', '```js\nx\n```')).toBe('```js\nx‸\n```')
  })
})

it('copies words as they read, and blocks as Markdown', () => {
  const { doc } = new Source('a **b** `c_d` https://example.com\n\n- x\n- **y**')
  expect(copiedText(doc.slice(3, 9))).toBe('b c_d ')
  expect(copiedText(doc.slice(0, doc.content.size))).toBe('a **b** `c_d` https://example.com\n\n- x\n- **y**')
})

describe('someone else’s change', () => {
  const update = (from: string, to: string) => {
    let state = at(from)
    state = state.apply(state.tr.insertText('!'))
    state = state.apply(updateTo(state, new Source(to).doc))
    expect(state.doc.eq(new Source(to).doc)).toBe(true)
    return write(state.apply(state.tr.insertText('‸')).doc)
  }

  it('leaves the cursor where it is in what stays', () => {
    expect(update('a\n\nb‸c\n\nd', 'new\n\na\n\nb!c\n\nD')).toBe('new\n\na\n\nb!‸c\n\nD')
    expect(update('a\n\nb‸c\n\n- d\n- e', '# a\n\nb!c\n\n- e')).toBe('# a\n\nb!‸c\n\n- e')
    expect(update('a‸', '')).toBe('‸')
  })

  it('isn’t undone with one’s own', () => {
    let state = at('a‸\n\nb')
    state = state.apply(state.tr.insertText('!'))
    state = state.apply(updateTo(state, new Source('a!\n\nB').doc))
    undo(state, (tr) => (state = state.apply(tr)))
    expect(write(state.doc)).toBe('a\n\nB')
  })
})

describe('finding a page to link to', () => {
  const page = (id: number, title: string) => ({ id, title, parent_id: null, position: id, version: 1, updated_at: '', depth: 0 })
  const tree = new Tree([page(1, 'My design'), page(2, 'Redesign'), page(3, 'Design'), page(4, 'Other')])

  it('puts the closest first', () => {
    expect(findPages(tree, ' DESIGN').map((found) => found.id)).toEqual([3, 1, 2])
    expect(findPages(tree, '', 2).map((found) => found.id)).toEqual([1, 2])
    expect(findPages(null, 'x')).toEqual([])
  })

  it('is told from typing an address', () => {
    expect(typedAddress(' example.com/a ')).toBe('https://example.com/a')
    expect(typedAddress('#/page/3')).toBe('#/page/3')
    expect(typedAddress('me@example.com')).toBe('mailto:me@example.com')
    for (const text of ['', 'design', 'design notes', 'v1.2', 'javascript:alert(1)']) expect(typedAddress(text), text).toBeNull()
  })
})
