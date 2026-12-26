import type { Page } from './api'

/** What a person edits. */
export type Text = { title: string; content: string }
/** The saved page an edit starts from. */
export type Base = Text & { version: number }

export type Status =
  /** What's shown is what's saved. */
  | 'saved'
  /** Typed, and saved in a moment. */
  | 'unsaved'
  | 'saving'
  /** The save didn't work (see `problem`). */
  | 'failed'
  /** The page changed meanwhile (see `conflict`): nothing is saved until the person chooses. */
  | 'conflict'
  /** The page was deleted meanwhile. */
  | 'deleted'

export type DraftState = {
  readonly text: Text
  readonly base: Base
  readonly status: Status
  readonly conflict: Page | null
  readonly problem: string | null
}

/** What a failed save says: an `ApiError`, or whatever a failed connection throws. */
type Failure = { message?: string; status?: number; current?: Page | null }

type Options = {
  save: (id: number, save: Base) => Promise<Page>
  /** Keeps unsaved text where a reload finds it; null once there is none. */
  keep?: (id: number, kept: { base: Base; text: Text } | null) => void
  /** Milliseconds without typing before it saves. */
  delay?: number
  /** Milliseconds before a save that couldn't reach the server is tried again. */
  retry?: number
}

const baseOf = ({ version, title, content }: Page): Base => ({ version, title, content })
const textOf = ({ title, content }: Text): Text => ({ title, content })
const same = (a: Text, b: Text) => a.title === b.title && a.content === b.content

/**
 * A page being shown and edited: saves what's typed by itself, always naming the version it's based
 * on, and takes in others' changes. While there's unsaved text, another change of the page never
 * replaces it, nor is replaced by it: that's a conflict, for the person to decide.
 */
export class PageDraft {
  readonly id: number
  private text: Text
  private base: Base
  private conflict: Page | null = null
  private problem: string | null = null
  private deleted = false
  private saving: Promise<void> | null = null
  /** A change that came during a save, looked at after it: it may be that save's own. */
  private held: Page | null = null
  private timer: ReturnType<typeof setTimeout> | undefined
  private state: DraftState
  private readonly listeners = new Set<() => void>()
  private readonly options: Options

  constructor(id: number, base: Base, text: Text, options: Options) {
    this.id = id
    this.base = base
    this.text = textOf(text)
    this.options = options
    this.state = this.snapshot()
    if (this.dirty()) this.schedule()
  }

  readonly getState = () => this.state

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => {
      this.listeners.delete(listener)
    }
  }

  /** Whether there's text that would be lost with this page. */
  get unsaved() {
    return this.saving !== null || this.dirty()
  }

  edit(change: Partial<Text>) {
    this.text = { ...this.text, ...change }
    this.problem = null
    this.schedule()
    this.changed()
  }

  /** The title as it's saved: an empty one goes back to what it was. */
  tidyTitle() {
    this.text = { ...this.text, title: this.payload().title }
    this.changed()
  }

  /** Saves now what's still waiting. */
  flush(): Promise<void> {
    clearTimeout(this.timer)
    return this.save()
  }

  /** The page as the server has it now, e.g. after someone changed it. */
  incoming(page: Page) {
    if (this.saving) {
      if (!this.held || page.version > this.held.version) this.held = page
      return
    }
    // An answer that was overtaken by a newer one.
    if (page.version < this.base.version) return
    this.take(page)
  }

  /** The page is gone, itself or with the one it was under. */
  gone() {
    this.deleted = true
    clearTimeout(this.timer)
    this.changed()
  }

  /** Settles a conflict with the other version: the text here is dropped. */
  takeTheirs() {
    if (!this.conflict) return
    this.base = baseOf(this.conflict)
    this.text = textOf(this.base)
    this.conflict = null
    this.changed()
  }

  /** Drops the unsaved text, e.g. of a page that was deleted. */
  takeSaved() {
    clearTimeout(this.timer)
    this.text = textOf(this.base)
    this.problem = null
    this.changed()
  }

  /** Settles a conflict with the text here, as a version on top of the other one. */
  saveMine(): Promise<void> {
    if (!this.conflict) return Promise.resolve()
    this.base = baseOf(this.conflict)
    this.conflict = null
    this.changed()
    return this.flush()
  }

  /** What a save would send. The backend trims titles, and takes no empty one. */
  private payload(): Text {
    // Control characters (a pasted line break or tab) can't be in a title.
    const title = this.text.title.replace(/\p{Cc}+/gu, ' ').trim()
    return { title: title || this.base.title, content: this.text.content }
  }

  private dirty() {
    return !same(this.payload(), this.base)
  }

  private take(page: Page) {
    const mine = this.payload()
    this.deleted = false
    this.conflict = null
    if (same(page, this.base)) {
      // Only moved, or nothing new.
      this.base = baseOf(page)
      if (this.dirty()) this.schedule()
    } else if (!this.dirty()) {
      this.base = baseOf(page)
      this.text = textOf(this.base)
    } else if (same(page, mine)) {
      this.base = baseOf(page)
    } else {
      this.conflict = page
      clearTimeout(this.timer)
    }
    this.changed()
  }

  private schedule(delay = this.options.delay ?? 800) {
    clearTimeout(this.timer)
    if (this.conflict || this.deleted || this.saving) return
    this.timer = setTimeout(() => void this.save(), delay)
  }

  private save(): Promise<void> {
    if (this.saving) return this.saving.then(() => this.flush())
    if (this.conflict || this.deleted || !this.dirty()) return Promise.resolve()
    this.problem = null
    const text = this.payload()
    this.saving = this.options
      .save(this.id, { version: this.base.version, ...text })
      .then(
        (page) => () => {
          this.base = baseOf(page)
          if (this.dirty()) this.schedule()
        },
        (failure: Failure) => () => this.failed(failure),
      )
      .then((settle) => {
        this.saving = null
        settle()
        const held = this.held
        this.held = null
        if (held && held.version > this.base.version) this.take(held)
        this.changed()
      })
    this.changed()
    return this.saving
  }

  private failed({ message, status, current }: Failure) {
    if (current) return this.take(current)
    if (status === 404) return this.gone()
    this.problem = message || 'the save failed'
    // The server can't be reached or has a problem: try again. Anything else is about this text,
    // and would be refused again.
    if (status === undefined || status === 401 || status >= 500) this.schedule(this.options.retry ?? 5000)
  }

  private snapshot(): DraftState {
    const status: Status = this.deleted
      ? 'deleted'
      : this.conflict
        ? 'conflict'
        : this.saving
          ? 'saving'
          : this.problem
            ? 'failed'
            : this.dirty()
              ? 'unsaved'
              : 'saved'
    return { text: this.text, base: this.base, status, conflict: this.conflict, problem: this.problem }
  }

  private changed() {
    this.state = this.snapshot()
    this.options.keep?.(this.id, this.unsaved ? { base: this.base, text: this.text } : null)
    for (const listener of this.listeners) listener()
  }
}
