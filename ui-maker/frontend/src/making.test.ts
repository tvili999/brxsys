import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Api, View } from './api'
import { createMaking, fixable } from './making'

const ready = (design: number, more: Partial<View & { state: 'ready' }> = {}): View => ({
  state: 'ready',
  design,
  html: `<p>${design}</p>`,
  can_go_back: false,
  answered: false,
  ...more,
})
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
    fix: vi.fn<Api['fix']>(async () => {}),
    back: vi.fn<Api['back']>(async () => {}),
    answered: vi.fn<Api['answered']>(async () => {}),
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
    expect(ui.getState()).toEqual({
      kind: 'ready',
      design: 1,
      html: '<p>1</p>',
      styles: 'css',
      canGoBack: false,
      busy: null,
      message: null,
    })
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

  it('has it fixed with what the user says and the errors it had, and shows it meanwhile', async () => {
    const api = fakeApi(ready(1), ready(1, { fixing: 300 }), ready(2, { can_go_back: true }), ready(1))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass()
    ui.heardError(7, 'of another design')
    for (let n = 1; n <= 12; n++) ui.heardError(1, `error ${n}`)
    ui.heardError(1, 'error 12')
    ui.fix('the button')
    ui.fix('twice')
    expect(fixable(ui.getState())).toBeUndefined()
    await pass()
    const errors = Array.from({ length: 10 }, (_, at) => `error ${at + 3}`)
    expect(api.fix.mock.calls).toEqual([['r', { design: 1, wrong: 'the button', errors }]])
    expect(ui.getState()).toMatchObject({ design: 1, html: '<p>1</p>', busy: { doing: 'fixing', written: 300 } })
    await pass(500)
    expect(ui.getState()).toMatchObject({ design: 2, busy: null, message: null, canGoBack: true })

    ui.goBack()
    ui.goBack()
    expect(ui.getState()).toMatchObject({ design: 2, busy: { doing: 'going back' } })
    await pass()
    expect(api.back.mock.calls).toEqual([['r', 2]])
    expect(ui.getState()).toMatchObject({ design: 1, busy: null, canGoBack: false })
    ui.goBack()
    ui.fix('')
    await pass()
    expect(api.back).toHaveBeenCalledTimes(1)
    expect(api.fix.mock.lastCall).toEqual(['r', { design: 1, wrong: '', errors }])
  })

  it('says why a fix failed, but not when it’s opened again', async () => {
    const failed = ready(1, { error: 'overloaded' })
    const api = fakeApi(failed)
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass()
    expect(ui.getState()).toMatchObject({ design: 1, message: null })
    ui.fix('x')
    await pass()
    expect(ui.getState()).toMatchObject({ design: 1, busy: null, message: 'The UI couldn’t be fixed: overloaded' })

    const opened = createMaking(fakeApi(ready(1, { fixing: 0 }), failed), 'r')
    opened.follow()
    await pass(500)
    expect(opened.getState()).toMatchObject({ message: 'The UI couldn’t be fixed: overloaded' })
  })

  it('keeps the UI when a fix or going back can’t be asked for', async () => {
    const api = fakeApi(ready(2, { can_go_back: true }))
    const down = async () => {
      throw new Error('error 502')
    }
    api.fix.mockImplementation(down)
    api.back.mockImplementation(down)
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass()
    ui.fix('x')
    await pass(20_000)
    expect(ui.getState()).toMatchObject({ design: 2, busy: null, message: 'The UI couldn’t be fixed: error 502' })
    ui.goBack()
    await pass(20_000)
    expect(ui.getState()).toMatchObject({ design: 2, busy: null, message: 'The UI couldn’t go back: error 502' })
  })

  it('has one fixed that never worked, when there’s code of it', async () => {
    const api = fakeApi({ state: 'failed', error: 'x', design: 3 }, { ...making, fixing: true }, ready(4))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass()
    ui.fix('')
    expect(ui.getState()).toEqual({ kind: 'making', written: 0, fixing: true })
    await pass(500)
    expect(api.fix).toHaveBeenCalledTimes(1)
    expect(ui.getState()).toMatchObject({ kind: 'ready', design: 4 })
    expect(fixable({ kind: 'failed', message: 'x', canRetry: true })).toBeUndefined()
  })

  it('stays as it is once it’s answered, also while it’s fixed', async () => {
    const api = fakeApi(ready(1), ready(1, { fixing: 300 }), ready(2))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass()
    ui.fix('x')
    await pass()
    ui.answered(1)
    await pass(10_000)
    expect(ui.getState()).toMatchObject({ design: 1, busy: null, message: null })
    expect(api.answered.mock.calls).toEqual([['r', 1]])
  })

  it('shows the design that was answered on another page', async () => {
    const api = fakeApi(ready(2), ready(1, { answered: true }))
    const ui = createMaking(api, 'r')
    ui.follow()
    await pass()
    ui.answeredElsewhere()
    await pass()
    expect(ui.getState()).toMatchObject({ design: 1 })
    expect(api.answered).not.toHaveBeenCalled()
  })

  it('has an answer kept that the backend missed', async () => {
    const missed = fakeApi(ready(1))
    missed.answered.mockRejectedValue(new Error('error 502'))
    const known = fakeApi(ready(1, { answered: true }))
    for (const api of [missed, known]) createMaking(api, 'r', true).follow()
    await pass()
    expect(missed.answered.mock.calls).toEqual([['r', 1]])
    expect(known.answered).not.toHaveBeenCalled()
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
