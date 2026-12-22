import { useEffect, useRef, useState } from 'react'

/** The key in a history entry's state that marks it as a modal's entry, with the entry's id. */
const MARK = 'bxModalEntry'

/** How long a `history.back()` of ours may take before we stop waiting for it. */
const BACK_TIMEOUT_MS = 1000

/** How often a `history.back()` that didn't reach the entry is tried again (see `back`). */
const BACK_RETRIES = 10

/** Where `pagehide` leaves how many modal entries were on top, by the page's URL (see `leftBehind`). */
const LEFT_KEY = `${MARK}:`

/** A modal's history entry; `remove` takes it back out once the modal closes some other way than Back. */
export type BackEntry = { remove(): void }

/** What the stack needs of the window. */
export type BackWindow = {
  history: History
  location: { href: string }
  addEventListener(type: 'popstate' | 'pagehide', listener: (event: Event) => void, capture: boolean): void
  /** Keeps the count of a frame's modal entries across a reload of the page around it. */
  sessionStorage?: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>
}

type LeftBehind = { length: number; entries: number }

type Entry = {
  id: string
  /** Back removed the entry: close the modal. */
  onBack: () => void
  /** Its modal closed some other way: the entry goes once it's on top. */
  removed: boolean
  /** Its pushing hasn't happened yet: it waits for a `history.back()` of ours to arrive first. */
  pending: boolean
  /** The page's state and URL while the entry is on top. The entry under it gets them once this
   * one goes, if the page replaced them meanwhile (`replaced`). */
  page: { state: unknown; url: string }
  replaced: boolean
}

function markOf(state: unknown): string | undefined {
  if (typeof state !== 'object' || state === null) return undefined
  const mark = (state as Record<string, unknown>)[MARK]
  return typeof mark === 'string' ? mark : undefined
}

function withMark(state: unknown, id: string): Record<string, unknown> {
  const base = typeof state === 'object' && state !== null && !Array.isArray(state) ? state : {}
  return { ...base, [MARK]: id }
}

function withoutMark(state: unknown): unknown {
  if (markOf(state) === undefined) return state
  const rest = { ...(state as Record<string, unknown>) }
  delete rest[MARK]
  // A state of null gets marked as an object of the mark alone (see `withMark`).
  return Object.keys(rest).length === 0 ? null : rest
}

/**
 * The history entries of the open modals in a window, so the browser's Back (or a phone's back
 * gesture, or the shell's back button) closes the top modal instead of leaving the page.
 *
 * - Opening a modal pushes an entry of its own with the same URL. Back from it calls its `onBack`;
 *   the `popstate` is then the stack's alone, so the page's own handlers (drawers, routers) don't
 *   take it for theirs.
 * - A modal closed some other way removes its entry with one `history.back()` at a time, never two
 *   at once (a double tap would leave the page). `afterBackEntries` runs code once they're gone.
 * - The page changing the URL while a modal's entry is on top (a confirmation that opens another
 *   page) would leave the entry under the new page, or have our `history.back()` undo the change.
 *   So `history.pushState` then takes the modal entry's place, `replaceState` is carried over to the
 *   entry under it once it goes, and both wait while a `history.back()` of ours is on its way.
 * - A reload with a modal open starts on the modal's entry with no modal: it steps back off it.
 *   A frame loads fresh when the page around it is reloaded, without its history state (so
 *   without the mark): `pagehide` leaves the count of entries on top in the session storage, and
 *   the next load of the same URL with the same history length steps back that many.
 */
export class BackStack {
  private readonly loadId = Math.random().toString(36).slice(2, 10)
  private nextId = 1
  private entries: Entry[] = []
  /** A `history.back()` of ours hasn't arrived yet. */
  private inFlight = false
  private timer: ReturnType<typeof setTimeout> | null = null
  private retries = 0
  private pumpQueued = false
  /** Stepping back off the entries of modals of an earlier load; the page as it was then. */
  private cleaning: { state: unknown; url: string } | null = null
  /** How many entries `cleaning` still steps back when they aren't marked (see `leftBehind`). */
  private cleanSteps = 0
  /** The page's own history calls made while a `history.back()` of ours was on its way. */
  private deferred: (() => void)[] = []
  private waiting: (() => void)[] = []
  private readonly push: History['pushState']
  private readonly replace: History['replaceState']

  private readonly win: BackWindow

  constructor(win: BackWindow) {
    this.win = win
    const { history } = win
    this.push = history.pushState.bind(history)
    this.replace = history.replaceState.bind(history)
    // Capture, on the window: before the page's own `popstate` handlers, whenever they were added.
    win.addEventListener('popstate', this.onPopState, true)
    win.addEventListener('pagehide', this.onPageHide, false)
    history.pushState = (state, unused, url) => this.onPush(state, unused, url)
    history.replaceState = (state, unused, url) => this.onReplace(state, unused, url)

    const left = this.leftBehind()
    if (markOf(history.state) !== undefined) {
      this.cleaning = { state: withoutMark(history.state), url: win.location.href }
      this.back()
    } else if (left) {
      this.cleaning = { state: history.state, url: win.location.href }
      this.cleanSteps = left
      this.back()
    }
  }

  private storage() {
    try {
      return this.win.sessionStorage ?? null
    } catch {
      // A sandboxed frame, or storage turned off.
      return null
    }
  }

  /**
   * How many entries of modals the last load of this URL left on top when it went, if we're still
   * on them: a frame (a package's page in the shell) loads fresh when the page around it is
   * reloaded, and its history state doesn't come back, so the marks can't tell. The same history
   * length tells it's still the same place in it. Read once: a later load doesn't step back again.
   */
  private leftBehind(): number {
    const storage = this.storage()
    if (!storage) return 0
    const key = LEFT_KEY + this.win.location.href
    try {
      const saved = storage.getItem(key)
      if (saved === null) return 0
      storage.removeItem(key)
      const left = JSON.parse(saved) as Partial<LeftBehind>
      if (left.length !== this.win.history.length || typeof left.entries !== 'number') return 0
      return Math.max(0, Math.min(left.entries, BACK_RETRIES))
    } catch {
      return 0
    }
  }

  private readonly onPageHide = () => {
    const mark = markOf(this.win.history.state)
    const placed = this.entries.filter((entry) => !entry.pending)
    const at = placed.findIndex((entry) => entry.id === mark)
    if (at < 0) return
    const left: LeftBehind = { length: this.win.history.length, entries: at + 1 }
    try {
      this.storage()?.setItem(LEFT_KEY + this.win.location.href, JSON.stringify(left))
    } catch {
      // Full or turned off: Back then does nothing once after a reload, as without this.
    }
  }

  /** Gives a modal that just opened an entry of its own: Back calls `onBack` (once). */
  pushEntry(onBack: () => void): BackEntry {
    const top = this.entries.at(-1)
    // A modal closed and another opened in the same moment (or React's strict mode running effects
    // twice): the closed one's entry is still on top, and becomes the new one's.
    if (top?.removed && !this.inFlight && markOf(this.win.history.state) === top.id) {
      top.removed = false
      top.onBack = onBack
      return this.handle(top)
    }
    const entry: Entry = {
      id: `${this.loadId}-${this.nextId++}`,
      onBack,
      removed: false,
      pending: true,
      page: { state: null, url: '' },
      replaced: false,
    }
    this.entries.push(entry)
    if (this.inFlight || this.cleaning) this.deferred.push(() => this.place(entry))
    else this.place(entry)
    return this.handle(entry)
  }

  /** Runs `then` once no modal's entry is waiting to be removed (now, if none is). */
  afterEntries(then: () => void) {
    if (this.settled()) then()
    else this.waiting.push(then)
  }

  private handle(entry: Entry): BackEntry {
    return {
      remove: () => {
        if (entry.removed || !this.entries.includes(entry)) return
        if (entry.pending) {
          // Never pushed: nothing to take back.
          this.entries = this.entries.filter((other) => other !== entry)
          return
        }
        entry.removed = true
        this.schedulePump()
      },
    }
  }

  private place(entry: Entry) {
    if (!entry.pending || !this.entries.includes(entry)) return
    const { history } = this.win
    entry.pending = false
    entry.page = { state: withoutMark(history.state), url: this.win.location.href }
    this.push(withMark(history.state, entry.id), '', this.win.location.href)
  }

  private settled() {
    return !this.inFlight && !this.cleaning && !this.pumpQueued && !this.entries.at(-1)?.removed
  }

  private back() {
    this.inFlight = true
    this.timer = setTimeout(() => {
      this.timer = null
      this.inFlight = false
      // Still on the entry: the step back went to an entry of a frame that's gone (a modal's page
      // that pushed entries of its own, in the shell), which changes nothing here. Again.
      const top = this.entries.at(-1)
      if (top?.removed && markOf(this.win.history.state) === top.id && this.retries < BACK_RETRIES) {
        this.retries += 1
        this.back()
        return
      }
      // A frame stepping back off the entries of its earlier load hears no `popstate` (in Chrome):
      // they were another document's. Go on counting.
      if (this.cleaning && this.cleanSteps > 1) {
        this.cleanSteps -= 1
        this.back()
        return
      }
      // It never came (the browser dropped it, or see above): don't wait for it any longer.
      this.retries = 0
      if (this.cleaning) {
        // Makes the entry this document's: an entry the page pushes on top of one of an earlier
        // document's gets no `popstate` on Back (Chrome), so Back would do nothing once.
        this.replace(this.cleaning.state, '', this.cleaning.url)
      }
      this.cleaning = null
      this.cleanSteps = 0
      this.entries = this.entries.filter((entry) => !entry.removed)
      this.runDeferred()
      this.pump()
    }, BACK_TIMEOUT_MS)
    this.win.history.back()
  }

  private arrived() {
    this.inFlight = false
    this.retries = 0
    if (this.timer !== null) clearTimeout(this.timer)
    this.timer = null
  }

  private runDeferred() {
    const deferred = this.deferred
    this.deferred = []
    for (const call of deferred) call()
  }

  private schedulePump() {
    if (this.pumpQueued) return
    this.pumpQueued = true
    queueMicrotask(() => {
      this.pumpQueued = false
      this.pump()
    })
  }

  /** Takes the next removed entry off the top, or runs what waits for them all to be gone. */
  private pump() {
    if (this.inFlight || this.cleaning) return
    const top = this.entries.at(-1)
    if (top?.removed) {
      if (markOf(this.win.history.state) === top.id) return this.back()
      // Something else is on top of it, which going back would undo: leave the removed ones be.
      this.entries = this.entries.filter((entry) => !entry.removed)
    }
    if (!this.settled()) return
    const waiting = this.waiting
    this.waiting = []
    for (const then of waiting) then()
  }

  private readonly onPopState = (event: Event) => {
    const { history } = this.win
    const mark = markOf(history.state)

    if (this.cleaning) {
      event.stopImmediatePropagation()
      if (this.cleanSteps > 0) this.cleanSteps -= 1
      if (this.cleanSteps > 0 || (mark !== undefined && !this.entries.some((entry) => entry.id === mark))) {
        this.arrived()
        this.back()
        return
      }
      // Off them: the page stays as it was loaded.
      const page = this.cleaning
      this.cleaning = null
      this.arrived()
      this.replace(page.state, '', page.url)
      this.runDeferred()
      this.pump()
      return
    }

    const placed = this.entries.filter((entry) => !entry.pending)
    const at = placed.findIndex((entry) => entry.id === mark)
    const popped = placed.slice(at + 1)
    if (popped.length === 0) return
    event.stopImmediatePropagation()
    this.entries = this.entries.filter((entry) => !popped.includes(entry))
    this.arrived()
    // The page changed its URL while the modal was open: keep that, rather than the one under it.
    const top = popped.at(-1)!
    if (popped.some((entry) => entry.replaced)) {
      const under = placed[at]
      if (under) {
        under.page = top.page
        under.replaced = true
      }
      this.replace(under ? withMark(top.page.state, under.id) : top.page.state, '', top.page.url)
    }
    for (const entry of popped.reverse()) {
      if (!entry.removed) entry.onBack()
    }
    this.runDeferred()
    this.pump()
  }

  private onPush(state: unknown, unused: string, url?: string | URL | null) {
    state = withoutMark(state)
    if (this.inFlight || this.cleaning) {
      this.deferred.push(() => this.onPush(state, unused, url))
      return
    }
    const top = this.entries.filter((entry) => !entry.pending).at(-1)
    if (top && markOf(this.win.history.state) === top.id) {
      // A new page from a modal: it takes the modal entry's place. The modal, if it stays open, has
      // no entry from now on.
      this.entries = this.entries.filter((entry) => entry !== top)
      this.replace(state, unused, url)
      this.schedulePump()
      return
    }
    this.push(state, unused, url)
  }

  private onReplace(state: unknown, unused: string, url?: string | URL | null) {
    state = withoutMark(state)
    if (this.inFlight || this.cleaning) {
      this.deferred.push(() => this.onReplace(state, unused, url))
      return
    }
    const top = this.entries.filter((entry) => !entry.pending).at(-1)
    if (top && markOf(this.win.history.state) === top.id) {
      // Keep the entry the modal's; the entry under it gets this once it goes.
      this.replace(withMark(state, top.id), unused, url)
      top.page = { state, url: this.win.location.href }
      top.replaced = true
      return
    }
    this.replace(state, unused, url)
  }
}

declare global {
  interface Window {
    /** One per window, kept across hot reloads of this module. */
    __bxBackStack?: BackStack
  }
}

const stack = typeof window === 'undefined' ? null : (window.__bxBackStack ??= new BackStack(window))

/** Gives an open modal a history entry of its own, so Back calls `onBack` instead of leaving the
 * page. Call `remove()` when the modal closes some other way. */
export function pushBackEntry(onBack: () => void): BackEntry {
  return stack?.pushEntry(onBack) ?? { remove() {} }
}

/** Runs `then` once the entries of modals that closed are out of the history, e.g. something that
 * changes the URL after a modal closed. */
export function afterBackEntries(then: () => void) {
  if (stack) stack.afterEntries(then)
  else then()
}

/** While `open`, Back calls `onClose` instead of leaving the page (see `BackStack`). */
export function useBackToClose(open: boolean, onClose: () => void) {
  const latest = useRef(onClose)
  // Counts the Backs, so a modal that stays open after one gets a new entry.
  const [backs, setBacks] = useState(0)
  useEffect(() => {
    latest.current = onClose
  })
  useEffect(() => {
    if (!open) return
    const entry = pushBackEntry(() => {
      latest.current()
      // The parent may keep it open (say, while it's saving): Back has used up its entry, so it gets
      // a new one once rendered, else the next Back would leave the page under it. When it does
      // close, `open` turns false in the same render and nothing is pushed.
      setBacks((count) => count + 1)
    })
    return () => entry.remove()
  }, [open, backs])
}
