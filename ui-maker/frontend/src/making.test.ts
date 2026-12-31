import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Api, View } from './api'
import { createMaking } from './making'

const ready = (design: number): View => ({ state: 'ready', design, html: `<p>${design}</p>` })
const making: View = { state: 'making', written: 1_200, fixing: false }

/** Answers with `views` one after the other, then with the last of them. An error is thrown. */
function fakeApi(...views: (View | null | Error)[]) {
  return {
    views,
    view: vi.fn<Api['view']>(async () => {
      const view = views.length > 1 ? views.shift()! : views[0]
      if (view instanceof Error) throw view
      return view
    }),
    broken: vi.fn<Api['broken']>(async () => {}),
    retry: vi.fn<Api['retry']>(async () => {}),
    styles: vi.fn<Api['styles']>(async () => 'css'),
  }
}

const pass = (ms = 0) => vi.advanceTimersByTimeAsync(ms)

describe('a UI being made', () => {
  beforeEach(() => void vi.useFakeTimers())
  afterEach(() => void vi.useRealTimers())

  it('says how far it is, then shows it', async () => {
    const api = fakeApi(making, ready(1))
    const ui = createMaking(api, 'r')
    const heard = vi.fn()
    ui.subscribe(heard)
    ui.follow()
    await pass()
    expect(ui.getState()).toEqual({ kind: 'making', written: 1_200, fixing: false })
    await pass(500)
    expect(ui.getState()).toEqual({ kind: 'ready', design: 1, html: '<p>1</p>', styles: 'css' })
    expect(heard).toHaveBeenCalledTimes(2)
    await pass(10_000)
    expect(api.view).toHaveBeenCalledTimes(2)
  })

  it('has a broken one written again', async () => {
    const api = fakeApi(ready(1), ready(2))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass()
    ui.broken(7, 'of one not shown')
    ui.broken(1, 'x is undefined')
    expect(ui.getState()).toEqual({ kind: 'making', written: 0, fixing: true })
    ui.broken(1, 'again')
    await pass()
    expect(api.broken.mock.calls).toEqual([['r', 1, 'x is undefined']])
    expect(ui.getState()).toMatchObject({ kind: 'ready', design: 2 })
  })

  it('makes a failed one again only when the user wants it', async () => {
    const api = fakeApi({ state: 'failed', error: 'overloaded' }, making, ready(1))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass(10_000)
    expect(ui.getState()).toEqual({ kind: 'failed', message: 'The UI couldn’t be made: overloaded', canRetry: true })
    expect(api.retry).not.toHaveBeenCalled()
    ui.retry()
    ui.retry()
    await pass(500)
    expect(api.retry).toHaveBeenCalledTimes(1)
    expect(ui.getState().kind).toBe('ready')
  })

  it('goes on when asking fails for a while', async () => {
    const down = new Error('error 502')
    const api = fakeApi(making, down, down, ready(1))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass(1_000)
    expect(ui.getState().kind).toBe('making')
    await pass(3_000)
    expect(ui.getState().kind).toBe('ready')
  })

  it('gives up when asking keeps failing, and then only asks again', async () => {
    const api = fakeApi(new Error('error 502'))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass(20_000)
    expect(ui.getState()).toMatchObject({ message: 'The UI couldn’t be loaded: error 502', canRetry: true })
    api.views[0] = ready(1)
    ui.retry()
    await pass()
    expect(ui.getState().kind).toBe('ready')
    expect(api.retry).not.toHaveBeenCalled()
  })

  it('says when there is none', async () => {
    for (const ui of [createMaking(fakeApi(null), 'r'), createMaking(fakeApi(ready(1)), undefined)]) {
      ui.follow()
      await pass()
      expect(ui.getState()).toMatchObject({ kind: 'failed', canRetry: false })
    }
  })

  it('stops when the page goes, and starts again', async () => {
    const api = fakeApi(making)
    const ui = createMaking(api, 'r')
    ui.follow()()
    ui.follow()
    await pass(1_000)
    expect(api.view.mock.calls.length).toBeLessThanOrEqual(4)
    const stop = ui.follow()
    stop()
    const calls = api.view.mock.calls.length
    await pass(5_000)
    expect(api.view).toHaveBeenCalledTimes(calls)
  })
})
