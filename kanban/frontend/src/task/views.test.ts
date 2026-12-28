import { expect, it } from 'vitest'
import type { PackageView, TaskDetail } from '../api'
import { contextFor, viewsFor } from './views'

const view = (name: string, needs: string[]): PackageView => ({ package: 'demo', name, title: name, icon: '', path: '/', needs, wide: false })

it('gives a task the views whose needed metadata it has', () => {
  const views = [view('always', []), view('mr', ['mr']), view('both', ['mr', 'env']), view('odd', ['constructor'])]
  const names = (metadata: Record<string, string>) => viewsFor(views, metadata).map(({ name }) => name)
  expect(names({})).toEqual(['always'])
  expect(names({ mr: '1' })).toEqual(['always', 'mr'])
  expect(names({ mr: '1', env: 'x', other: 'y' })).toEqual(['always', 'mr', 'both'])
})

it('tells a view only the metadata it needs', () => {
  const task = { id: 7, board_id: 3, title: 'Search', description: 'private', metadata: { mr: '1', secret: 'x' } } as unknown as TaskDetail
  expect(contextFor(view('mr', ['mr', 'env']), task)).toEqual({ task: { id: 7, board_id: 3, title: 'Search' }, metadata: { mr: '1' } })
})
