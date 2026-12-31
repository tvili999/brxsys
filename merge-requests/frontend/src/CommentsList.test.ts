import { createElement, type ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { expect, it, vi } from 'vitest'
import { CommentsList } from './CommentsList'
import { DeskContext, type TalkView } from './useDesk'

// Both need a browser as soon as they're loaded.
vi.mock('./session', () => ({}))
vi.mock('@brxsys/ui-kit', () => ({
  Button: ({ children }: { children: ReactNode }) => createElement('button', null, children),
  EmptyState: ({ title, description }: { title: string; description?: string }) => createElement('p', null, title, description),
}))

function show(mayComment: boolean, whyNot: string | null) {
  const desk = { mayComment, writing: null }
  const view = { grouped: { files: [], apart: [], all: [] }, problem: null, loaded: true, whyNot, desk } as unknown as TalkView
  const list = createElement(CommentsList, { view, filter: 'all', onFilter() {}, current: null, onGo() {}, onStart() {} })
  return renderToStaticMarkup(createElement(DeskContext, { value: view.desk }, list))
}

it('offers to comment only to those who may, and tells the others why', () => {
  expect(show(true, null)).toMatch(/Pick a line’s number[^]*Comment on the whole MR/)
  const readOnly = show(false, 'It’s locked.')
  expect(readOnly).toContain('It’s locked.')
  expect(readOnly).not.toMatch(/Pick a line|Comment on/)
})
