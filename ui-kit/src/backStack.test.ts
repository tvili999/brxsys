import { describe, expect, it, vi } from 'vitest'
import { BackStack, type BackWindow } from './backStack'

type Listener = { fn: (event: Event) => void; capture: boolean }

/** A window's session history as browsers keep it: `back()` arrives later, as a `popstate`. */
class FakeWindow {
  entries: { state: unknown; url: string }[]
  index: number
  private listeners: Listener[] = []
  private traversals: number[] = []
  /** What the page's own `popstate` handler heard (a router, a drawer). */
  heard: string[] = []

  constructor(urls: string[], states: unknown[] = []) {
    this.entries = urls.map((url, i) => ({ state: states[i] ?? null, url }))
    this.index = urls.length - 1
    this.sync()
    this.addEventListener('popstate', () => this.heard.push(this.url), false)
  }

  get url() {
    return this.entries[this.index].url
  }

  location = { href: '' }

  private resolve = (url?: string | URL | null) => {
    if (url == null) return this.url
    const resolved = new URL(String(url), `https://brx.test${this.url}`)
    return resolved.pathname + resolved.hash
  }

  history = {
    state: null as unknown,
    pushState: (state: unknown, _unused: string, url?: string | URL | null) => {
      const next = { state: structuredClone(state), url: this.resolve(url) }
      this.entries.splice(this.index + 1, Infinity, next)
      this.index += 1
      this.sync()
    },
    replaceState: (state: unknown, _unused: string, url?: string | URL | null) => {
      this.entries[this.index] = { state: structuredClone(state), url: this.resolve(url) }
      this.sync()
    },
    back: () => {
      this.traversals.push(-1)
    },
  }

  /** Brings `history.state` and `location` up to the current entry. */
  sync() {
    this.history.state = this.entries[this.index].state
    this.location.href = `https://brx.test${this.url}`
  }

  addEventListener(_type: 'popstate', fn: (event: Event) => void, capture: boolean) {
    this.listeners.push({ fn, capture })
  }

  /** The user pressing Back. */
  userBack() {
    this.traverse(-1)
  }

  traverse(delta: number) {
    const next = this.index + delta
    if (next < 0 || next >= this.entries.length) return
    this.index = next
    this.sync()
    let stopped = false
    const event = { stopImmediatePropagation: () => (stopped = true) } as unknown as Event
    const ordered = [...this.listeners.filter((l) => l.capture), ...this.listeners.filter((l) => !l.capture)]
    for (const listener of ordered) {
      if (stopped) break
      listener.fn(event)
    }
  }

  /** Lets microtasks run and the `history.back()` calls asked for arrive, one after the other. */
  async settle() {
    for (let i = 0; i < 20; i++) {
      await Promise.resolve()
      const delta = this.traversals.shift()
      if (delta !== undefined) this.traverse(delta)
    }
  }

  urls() {
    return this.entries.map((entry) => entry.url)
  }
}

function setup(urls = ['/start', '/a'], states?: unknown[]) {
  const win = new FakeWindow(urls, states)
  const stack = new BackStack(win as unknown as BackWindow)
  return { win, stack, history: win.history as unknown as History }
}

describe('BackStack', () => {
  it('closes the modal on Back and stays on the page; the next Back leaves it', async () => {
    const { win, stack } = setup()
    const onBack = vi.fn()
    stack.pushEntry(onBack)
    expect(win.urls()).toEqual(['/start', '/a', '/a'])

    win.userBack()
    expect(onBack).toHaveBeenCalledTimes(1)
    expect(win.url).toBe('/a')
    // The page's own handlers don't take it for theirs.
    expect(win.heard).toEqual([])

    win.userBack()
    expect(win.url).toBe('/start')
    expect(win.heard).toEqual(['/start'])
    expect(onBack).toHaveBeenCalledTimes(1)
  })

  it('takes the entry back out when the modal closes some other way', async () => {
    const { win, stack } = setup()
    const onBack = vi.fn()
    stack.pushEntry(onBack).remove()
    await win.settle()
    expect(win.index).toBe(1)
    expect(win.url).toBe('/a')
    expect(onBack).not.toHaveBeenCalled()
    expect(win.heard).toEqual([])
    // Back then goes on as if the modal had never opened.
    win.userBack()
    expect(win.url).toBe('/start')
  })

  it('removes an entry only once, however often it is asked to', async () => {
    const { win, stack } = setup()
    const entry = stack.pushEntry(() => {})
    entry.remove()
    entry.remove()
    await win.settle()
    entry.remove()
    await win.settle()
    expect(win.index).toBe(1)
    expect(win.url).toBe('/a')
  })

  it('closes only the top one of stacked modals on Back', async () => {
    const { win, stack } = setup()
    const lower = vi.fn()
    const upper = vi.fn()
    stack.pushEntry(lower)
    stack.pushEntry(upper)
    win.userBack()
    expect(upper).toHaveBeenCalledTimes(1)
    expect(lower).not.toHaveBeenCalled()
    win.userBack()
    expect(lower).toHaveBeenCalledTimes(1)
    expect(win.index).toBe(1)
  })

  it('takes out the entries of stacked modals closed at once, one Back at a time', async () => {
    const { win, stack } = setup()
    const lower = stack.pushEntry(() => {})
    const upper = stack.pushEntry(() => {})
    upper.remove()
    lower.remove()
    await win.settle()
    expect(win.index).toBe(1)
    expect(win.urls().slice(0, 2)).toEqual(['/start', '/a'])
  })

  it('lets a page opened from a modal take the modal entry’s place', async () => {
    const { win, stack, history } = setup()
    const entry = stack.pushEntry(() => {})
    // A confirmation that opens another page: the page navigates, then the modal closes.
    history.pushState(null, '', '/b')
    entry.remove()
    await win.settle()
    expect(win.urls()).toEqual(['/start', '/a', '/b'])
    expect(win.url).toBe('/b')
    win.userBack()
    expect(win.url).toBe('/a')
  })

  it('keeps a URL the page replaced while the modal was open', async () => {
    const { win, stack, history } = setup(['/start', '/a#5'])
    const entry = stack.pushEntry(() => {})
    history.replaceState(null, '', '/a')
    expect(win.url).toBe('/a')
    entry.remove()
    await win.settle()
    expect(win.index).toBe(1)
    expect(win.url).toBe('/a')
    expect(win.entries[1].state).toBeNull()
  })

  it('keeps a replaced URL when Back closes the modal too', async () => {
    const { win, stack, history } = setup(['/start', '/a#5'])
    const onBack = vi.fn()
    stack.pushEntry(onBack)
    history.replaceState(null, '', '/a#6')
    win.userBack()
    expect(onBack).toHaveBeenCalledTimes(1)
    expect(win.url).toBe('/a#6')
    expect(win.index).toBe(1)
  })

  it('holds the page’s history calls back while a Back of its own is on its way', async () => {
    const { win, stack, history } = setup()
    stack.pushEntry(() => {}).remove()
    await Promise.resolve()
    // The `history.back()` is asked for, not there yet: pushing now would have it undone.
    history.pushState(null, '', '/b')
    await win.settle()
    expect(win.urls()).toEqual(['/start', '/a', '/b'])
    expect(win.url).toBe('/b')
  })

  it('opens a modal right after one closed without a dead entry', async () => {
    const { win, stack } = setup()
    stack.pushEntry(() => {}).remove()
    await Promise.resolve()
    const onBack = vi.fn()
    stack.pushEntry(onBack)
    await win.settle()
    expect(win.urls()).toEqual(['/start', '/a', '/a'])
    expect(onBack).not.toHaveBeenCalled()
    win.userBack()
    expect(onBack).toHaveBeenCalledTimes(1)
    expect(win.index).toBe(1)
  })

  it('reuses the entry when a modal closes and opens in the same moment (strict mode effects)', async () => {
    const { win, stack } = setup()
    stack.pushEntry(() => {}).remove()
    const onBack = vi.fn()
    stack.pushEntry(onBack)
    await win.settle()
    expect(win.urls()).toEqual(['/start', '/a', '/a'])
    win.userBack()
    expect(onBack).toHaveBeenCalledTimes(1)
  })

  it('runs what waits for the entries once they are gone', async () => {
    const { win, stack } = setup()
    const then = vi.fn()
    stack.pushEntry(() => {}).remove()
    stack.afterEntries(() => then(win.index))
    expect(then).not.toHaveBeenCalled()
    await win.settle()
    expect(then).toHaveBeenCalledWith(1)
    const now = vi.fn()
    stack.afterEntries(now)
    expect(now).toHaveBeenCalled()
  })

  it('tries again when its Back went to an entry of a frame that is gone', async () => {
    vi.useFakeTimers()
    try {
      const { win, stack } = setup()
      const entry = stack.pushEntry(() => {})
      // The first step back lands on a removed frame's entry: nothing happens in this window.
      const back = win.history.back
      let calls = 0
      win.history.back = () => {
        calls += 1
        if (calls > 1) back()
      }
      const then = vi.fn()
      entry.remove()
      stack.afterEntries(then)
      await win.settle()
      expect(win.index).toBe(2)
      expect(then).not.toHaveBeenCalled()
      vi.advanceTimersByTime(1000)
      await win.settle()
      expect(calls).toBe(2)
      expect(win.index).toBe(1)
      expect(then).toHaveBeenCalled()
    } finally {
      vi.useRealTimers()
    }
  })

  it('steps back off the entries of modals that were open before a reload', async () => {
    const mark = { bxModalEntry: 'old-1' }
    const top = { bxModalEntry: 'old-2' }
    const { win } = setup(['/start', '/a', '/a', '/a'], [null, null, mark, top])
    await win.settle()
    expect(win.index).toBe(1)
    expect(win.url).toBe('/a')
    expect(win.heard).toEqual([])
  })

  it('leaves a navigation it didn’t see alone', async () => {
    const { win, stack } = setup()
    const entry = stack.pushEntry(() => {})
    // Pushed past the stack, as by following a fragment link.
    win.entries.push({ state: null, url: '/a#x' })
    win.index += 1
    win.sync()
    entry.remove()
    const then = vi.fn()
    stack.afterEntries(then)
    await win.settle()
    expect(win.url).toBe('/a#x')
    expect(then).toHaveBeenCalled()
  })
})
