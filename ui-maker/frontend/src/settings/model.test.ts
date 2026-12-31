import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Choice, Level, LevelSettings, Settings, SettingsApi } from './api'
import { choiceOf, createSettingsModel } from './model'

const level = (level: Level, chosen: LevelSettings['chosen'] = null): LevelSettings => ({
  level,
  preferred: 'A',
  chosen,
  uses: null,
  problem: null,
  usage: { uis: 0, input_tokens: 0, output_tokens: 0 },
})

const model = (id: string, efforts: ('low' | 'high')[]) => ({ id, name: id, hint: null, efforts, default_effort: null })

/** A backend that keeps what's chosen. */
function fakeApi() {
  const chosen: Partial<Record<Level, Choice | null>> = {}
  const read = (of: Level) => level(of, chosen[of] ? { ...chosen[of], name: chosen[of].model } : null)
  const settings = (): Settings => ({
    levels: [read('fast'), read('capable')],
    providers: [
      { id: 'p', name: 'P', dev: false, problem: null, models: [model('a', ['low', 'high']), model('b', [])] },
    ],
  })
  return {
    load: vi.fn<SettingsApi['load']>(async () => settings()),
    choose: vi.fn<SettingsApi['choose']>(async (level, choice) => void (chosen[level] = choice)),
  }
}

const pass = (ms = 0) => vi.advanceTimersByTimeAsync(ms)

describe('the settings', () => {
  beforeEach(() => void vi.useFakeTimers())
  afterEach(() => void vi.useRealTimers())

  const open = async (api: SettingsApi) => {
    const page = createSettingsModel(api)
    const stop = page.follow()
    await pass()
    const choice = (at: 0 | 1) => choiceOf(page.getState(), page.getState().settings!.levels[at])
    return { page, stop, choice }
  }

  it('saves a model at low effort, if it has one', async () => {
    const api = fakeApi()
    const { page, choice } = await open(api)
    page.chooseModel('fast', { provider: 'p', model: 'a' })
    expect(choice(0)).toEqual({ provider: 'p', model: 'a', effort: 'low' })
    expect(choice(1)).toBeNull()
    page.chooseEffort('fast', 'high')
    page.chooseModel('capable', { provider: 'p', model: 'b' })
    await pass()
    page.chooseModel('fast', null)
    page.chooseModel('fast', { provider: 'p', model: 'gone' })
    page.chooseEffort('fast', 'high')
    await pass()
    expect(api.choose.mock.calls).toEqual([
      ['fast', { provider: 'p', model: 'a', effort: 'low' }],
      ['fast', { provider: 'p', model: 'a', effort: 'high' }],
      ['capable', { provider: 'p', model: 'b', effort: null }],
      ['fast', null],
    ])
    expect(page.getState().saving).toEqual({})
    expect(choice(0)).toBeNull()
    expect(choice(1)).toMatchObject({ model: 'b' })
  })

  it('goes back to what was saved when a change fails, and says why', async () => {
    const api = fakeApi()
    const { page, choice } = await open(api)
    api.choose.mockRejectedValueOnce(new Error('P doesn’t answer'))
    page.chooseModel('fast', { provider: 'p', model: 'a' })
    await pass()
    expect(choice(0)).toBeNull()
    expect(page.getState().saveErrors).toEqual({ fast: 'P doesn’t answer' })
    page.chooseModel('fast', { provider: 'p', model: 'b' })
    expect(page.getState().saveErrors).toEqual({})
  })

  it('isn’t confused by an answer from before a change', async () => {
    const api = fakeApi()
    const { page, choice } = await open(api)
    const old = await api.load()
    let answer: (settings: Settings) => void = () => {}
    api.load.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)))
    await pass(10_000)
    page.chooseModel('fast', { provider: 'p', model: 'a' })
    answer(old)
    await pass()
    expect(choice(0)).toMatchObject({ model: 'a' })
  })

  it('keeps asking, and keeps what’s there when that fails', async () => {
    const api = fakeApi()
    api.load.mockRejectedValueOnce(new Error('error 502'))
    const { page, stop } = await open(api)
    expect(page.getState()).toMatchObject({ settings: null, loadError: 'error 502' })
    await pass(10_000)
    expect(page.getState().loadError).toBeNull()
    api.load.mockRejectedValueOnce(new Error('error 502'))
    await pass(10_000)
    expect(page.getState().loadError).toBe('error 502')
    expect(page.getState().settings).not.toBeNull()
    stop()
    api.load.mockClear()
    await pass(60_000)
    expect(api.load).not.toHaveBeenCalled()
  })
})
