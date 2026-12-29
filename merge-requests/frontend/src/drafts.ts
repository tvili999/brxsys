import { fields, oneOf, text } from './contract'
import { readPlace, type Place } from './discussions'

/** What the user is writing. It stays in the browser until it's surely sent. */
export type Draft = {
  id: string
  /** A new discussion, an answer in one, or a new text for one's own comment. */
  kind: 'start' | 'reply' | 'edit'
  /** Where a new discussion is. Null on the whole merge request. */
  place: Place | null
  discussion: string | null
  comment: string | null
  body: string
  /** The comment's text when the user began to change it. */
  was?: string
  /** Set while it isn't known whether it arrived. */
  sent: Sent | null
  /** The texts that were sent and not found before the user went on writing. They can still arrive. */
  tried?: (Sent & { body: string })[]
}

export type Sent = {
  at: number
  /** The user's comments with the same text from before, which aren't this one. */
  before: string[]
}

/** The part of the browser's storage that's needed. */
export type Kept = Pick<Storage, 'length' | 'key' | 'getItem' | 'setItem' | 'removeItem'>

function readSent(data: unknown): Sent {
  const { at, before } = fields(data)
  return { at: Number(at) || 0, before: Array.isArray(before) ? before.map(String) : [] }
}

function readDraft(id: string, json: string): Draft | null {
  try {
    const from = fields(JSON.parse(json))
    const kind = oneOf(from.kind, ['start', 'reply', 'edit'])
    if (!kind) return null
    return {
      id,
      kind,
      place: from.place ? readPlace(from.place) : null,
      discussion: from.discussion ? text(from, 'discussion') : null,
      comment: from.comment ? text(from, 'comment') : null,
      body: text(from, 'body'),
      ...(typeof from.was === 'string' && { was: from.was }),
      sent: from.sent ? readSent(from.sent) : null,
      ...(Array.isArray(from.tried) && { tried: from.tried.map((it) => ({ ...readSent(it), body: text(fields(it), 'body') })) }),
    }
  } catch {
    return null
  }
}

/**
 * The drafts of one user at one merge request. Each has its own entry in the browser's storage, so
 * tabs don't overwrite each other's, and a change in one tab shows in the others.
 */
export class Drafts {
  private all = new Map<string, Draft>()
  private listed: Draft[] = []
  /** Those that the storage didn't take. */
  private readonly unkept = new Set<string>()
  private readonly listeners = new Set<() => void>()
  private readonly storage: Kept | null
  private readonly prefix: string

  /** `prefix` starts the names of these drafts' entries. */
  constructor(storage: Kept | null, prefix: string) {
    this.storage = storage
    this.prefix = prefix
    this.safely((kept) => {
      const names = Array.from({ length: kept.length }, (_, at) => kept.key(at) ?? '')
      for (const name of names) this.changed(name, kept.getItem(name))
    })
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  /** The same list until something changes. */
  readonly list = () => this.listed

  get(id: string): Draft | null {
    return this.all.get(id) ?? null
  }

  put(draft: Draft) {
    this.all.set(draft.id, draft)
    const written = !!draft.body.trim() && draft.body !== draft.was
    const done = this.safely((kept) => {
      if (written || draft.sent) kept.setItem(this.prefix + draft.id, JSON.stringify(draft))
      else kept.removeItem(this.prefix + draft.id)
    })
    if (done) this.unkept.delete(draft.id)
    else this.unkept.add(draft.id)
    this.tell()
  }

  /** Whether the draft would still be there on the next page. */
  keeps(id: string): boolean {
    return !this.unkept.has(id)
  }

  remove(id: string) {
    if (!this.all.delete(id)) return
    this.unkept.delete(id)
    this.safely((kept) => kept.removeItem(this.prefix + id))
    this.tell()
  }

  /** Another tab changed an entry of the storage. */
  changed(name: string, json: string | null) {
    if (!name.startsWith(this.prefix)) return
    const id = name.slice(this.prefix.length)
    const draft = json === null ? null : readDraft(id, json)
    if (draft) this.all.set(id, draft)
    else if (!this.all.delete(id)) return
    this.tell()
  }

  private tell() {
    this.listed = [...this.all.values()]
    this.listeners.forEach((listener) => listener())
  }

  /** Storage can be full or switched off. The drafts are still there while the page is. Says whether it worked. */
  private safely(act: (kept: Kept) => void): boolean {
    try {
      if (this.storage) act(this.storage)
      return this.storage !== null
    } catch (err) {
      console.warn('the browser doesn’t keep the drafts', err)
      return false
    }
  }
}
