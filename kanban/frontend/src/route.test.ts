import { describe, expect, it } from 'vitest'
import { parseRoute, routeHash, type Route } from './route'

describe('parseRoute', () => {
  it('reads boards and their automations', () => {
    expect(parseRoute('')).toMatchObject({ board: null, task: null })
    expect(parseRoute('#/elsewhere')).toMatchObject({ board: null, task: null })
    expect(parseRoute('#/board/3')).toMatchObject({ board: 3, task: null, automations: false })
    expect(parseRoute('#/board/3/automations')).toMatchObject({ board: 3, automations: true, column: null })
    expect(parseRoute('#/board/3/automations/8')).toMatchObject({ board: 3, automations: true, column: 8 })
  })

  it('opens Comments for a link from before the tabs', () => {
    expect(parseRoute('#/board/3/task/7')).toMatchObject({ board: 3, task: 7, tab: 'comments' })
    expect(parseRoute('#/board/3/task/7/')).toMatchObject({ board: 3, task: 7, tab: 'comments' })
  })

  it('reads the tab, run and step', () => {
    expect(parseRoute('#/board/3/task/7/comments')).toMatchObject({ task: 7, tab: 'comments' })
    expect(parseRoute('#/board/3/task/7/activity')).toMatchObject({ task: 7, tab: 'activity' })
    expect(parseRoute('#/board/3/task/7/execution')).toMatchObject({ tab: 'execution', run: null, step: null })
    expect(parseRoute('#/board/3/task/7/execution/12')).toMatchObject({ tab: 'execution', run: 12, step: null })
    expect(parseRoute('#/board/3/task/7/execution/12/40')).toMatchObject({ tab: 'execution', run: 12, step: 40 })
  })

  it('reads a tab of another package', () => {
    expect(parseRoute('#/board/3/task/7/view/merge-requests/review')).toMatchObject({ task: 7, tab: 'view/merge-requests/review' })
    expect(parseRoute('#/board/3/task/7/view/dev_a.b/x_1/more')).toMatchObject({ tab: 'view/dev_a.b/x_1' })
    for (const part of ['view', 'view/', 'view/a', 'view/a/', 'view//b', 'view/a%2Fb/c', 'views/a/b']) {
      expect(parseRoute(`#/board/3/task/7/${part}`)).toMatchObject({ tab: 'comments' })
    }
  })

  it('opens what is nearest for what it does not know', () => {
    expect(parseRoute('#/board/3/task/7/files')).toMatchObject({ task: 7, tab: 'comments' })
    expect(parseRoute('#/board/3/task/7/executions/12')).toMatchObject({ task: 7, tab: 'comments' })
    expect(parseRoute('#/board/3/task/7/execution/last/40')).toMatchObject({ tab: 'execution', run: null, step: null })
    expect(parseRoute('#/board/3/task/7/execution/12/first')).toMatchObject({ tab: 'execution', run: 12, step: null })
    expect(routeHash(parseRoute('#/board/3/task/7/activity/12'))).toBe('#/board/3/task/7/activity')
  })
})

describe('routeHash', () => {
  it('names the tab of a task, Comments when it has none', () => {
    expect(routeHash({ board: 3, task: 7 })).toBe('#/board/3/task/7/comments')
    expect(routeHash({ board: 3, task: 7, tab: 'activity' })).toBe('#/board/3/task/7/activity')
  })

  it('has a run only in the execution tab, and a step only with a run', () => {
    expect(routeHash({ board: 3, task: 7, tab: 'execution', run: 12, step: 40 })).toBe('#/board/3/task/7/execution/12/40')
    expect(routeHash({ board: 3, task: 7, tab: 'execution', step: 40 })).toBe('#/board/3/task/7/execution')
    expect(routeHash({ board: 3, task: 7, tab: 'comments', run: 12 })).toBe('#/board/3/task/7/comments')
  })

  it('writes what parseRoute reads', () => {
    const routes: Route[] = [
      { board: null, task: null },
      { board: 3, task: null },
      { board: 3, task: null, automations: true },
      { board: 3, task: null, automations: true, column: 8 },
      { board: 3, task: 7, tab: 'comments' },
      { board: 3, task: 7, tab: 'activity' },
      { board: 3, task: 7, tab: 'execution' },
      { board: 3, task: 7, tab: 'view/demo_app/demo' },
      { board: 3, task: 7, tab: 'execution', run: 12 },
      { board: 3, task: 7, tab: 'execution', run: 12, step: 40 },
    ]
    for (const route of routes) expect(parseRoute(routeHash(route))).toMatchObject(route)
  })
})
