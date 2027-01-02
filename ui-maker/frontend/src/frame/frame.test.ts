import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { frameDocument, SANDBOX } from './document'
import { watchStart } from './starting'

describe('the document of a generated UI', () => {
  const page = frameDocument({
    html: '<p id="mine">Hi</p>',
    input: { text: '</script><script>alert(1)</script><!--' },
    styles: '.bx{}',
    theme: 'dark',
  })

  it('has its policy before anything else, and no network in it', () => {
    expect(SANDBOX).toBe('allow-scripts')
    const [policy] = /<meta http-equiv="Content-Security-Policy" content="[^"]+">/.exec(page)!
    expect(page.slice(0, page.indexOf(policy))).toBe('<!doctype html>\n<html data-theme="dark">\n<head>\n')
    expect(policy).toContain("default-src 'none'")
    expect(policy).not.toMatch(/https?:|\*|'self'|connect-src|frame-src|unsafe-eval/)
  })

  it('keeps the data inside its script', () => {
    expect(page).not.toContain('alert(1)</script>')
    const [, json] = /window\.ui = \{ input: (.*) \}<\/script>/.exec(page)!
    expect(JSON.parse(json)).toEqual({ text: '</script><script>alert(1)</script><!--' })
  })

  it('has the runtime before the generated code', () => {
    expect(page.indexOf('ResizeObserver')).toBeGreaterThan(0)
    expect(page.indexOf('ResizeObserver')).toBeLessThan(page.indexOf('id="mine"'))
  })

  it('says which line the generated code starts on', () => {
    const [, line] = /<main data-line="(\d+)">/.exec(page)!
    expect(page.split('\n')[Number(line) - 1]).toContain('<p id="mine">')
  })

  it('has what the user is asked for, and their answer, before the generated code', () => {
    expect(page).not.toContain('<script>window.ask')
    const output = { type: 'object', title: '</script>' }
    const asking = frameDocument({ html: '<p id="mine">', input: {}, ask: { output, answer: { a: 1 } }, styles: '', theme: '' })
    const [, json] = /<script>window\.ask = (.*)<\/script>/.exec(asking)!
    expect(JSON.parse(json)).toEqual({ output, answer: { a: 1 } })
    expect(asking.indexOf('window.ask = {')).toBeLessThan(asking.indexOf('delete window.ask'))
    expect(asking).toContain('\nfunction misfit(')
    const [, line] = /<main data-line="(\d+)">/.exec(asking)!
    expect(asking.split('\n')[Number(line) - 1]).toContain('<p id="mine">')
  })

  it('takes only a theme it knows', () => {
    expect(frameDocument({ html: '', input: {}, styles: '', theme: '"><script>' })).toContain('data-theme="light">')
  })
})

describe('starting a generated UI', () => {
  const listeners = { onStarted: vi.fn(), onHeight: vi.fn(), onBroken: vi.fn(), onError: vi.fn() }
  const started = { type: 'started', empty: false, height: 99.5 }

  beforeEach(() => void vi.useFakeTimers())
  afterEach(() => {
    vi.useRealTimers()
    vi.clearAllMocks()
  })

  it('shows it at its height, within limits', () => {
    const watch = watchStart(listeners)
    watch.hear(started)
    watch.hear(started)
    expect(listeners.onStarted).toHaveBeenCalledTimes(1)
    for (const height of [0, 5_000, NaN, '9', undefined]) watch.hear({ type: 'size', height })
    expect(listeners.onHeight.mock.calls).toEqual([[100], [1], [1_150]])
    for (const odd of [null, undefined, 'x', 3, {}]) watch.hear(odd)
    vi.advanceTimersByTime(60_000)
    expect(listeners.onBroken).not.toHaveBeenCalled()
  })

  it('is broken once by an error, by showing nothing or by never starting', () => {
    watchStart(listeners).hear({ type: 'started', empty: true, height: 0 })
    expect(listeners.onBroken).toHaveBeenLastCalledWith('it shows nothing')
    watchStart(listeners).hear({ ...started, ignored: true })
    expect(listeners.onBroken).toHaveBeenLastCalledWith('it doesn’t show the answer')
    watchStart(listeners)
    vi.advanceTimersByTime(20_000)
    expect(listeners.onBroken).toHaveBeenLastCalledWith('it didn’t finish starting')
    const watch = watchStart(listeners)
    watch.hear(started)
    watch.hear({ type: 'error', error: 'x is undefined' })
    watch.hear({ type: 'error', error: 'another' })
    expect(listeners.onBroken).toHaveBeenLastCalledWith('x is undefined')
    expect(listeners.onBroken).toHaveBeenCalledTimes(4)
  })

  it('only passes on errors that come later, and none after it went', () => {
    const watch = watchStart(listeners)
    watch.hear(started)
    vi.advanceTimersByTime(1_000)
    watch.hear({ type: 'error', error: 'from a click' })
    watch.hear({ type: 'error', error: 'x'.repeat(5_000) })
    const gone = watchStart(listeners)
    gone.stop()
    gone.hear({ type: 'error', error: 'x' })
    vi.advanceTimersByTime(60_000)
    expect(listeners.onBroken).not.toHaveBeenCalled()
    expect(listeners.onError.mock.calls).toEqual([['from a click'], ['x'.repeat(1_000)]])
  })
})
