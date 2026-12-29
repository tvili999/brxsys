import { fields, oneOf, text } from './contract'
import { readPlace, type Place } from './discussions'
import type { Kept } from './kept'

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
  /** The names of the entries that couldn't be taken over yet, by their drafts' ids. */
  private readonly behind = new Map<string, string>()
  private readonly listeners = new Set<() => void>()
  private readonly storage: Kept | null
  private readonly prefix: string

  /** `prefix` starts the names of these drafts' entries. Those that start with `former` are taken over. */
  constructor(storage: Kept | null, prefix: string, former: string | null = null) {
    this.storage = storage
    this.prefix = prefix
    this.safely((kept) => {
      const names = Array.from({ length: kept.length }, (_, at) => kept.key(at) ?? '')
      for (const name of names) this.changed(name, kept.getItem(name))
      if (former === null) return
      for (const name of names) if (name.startsWith(former)) this.takeOver(kept, name, name.slice(former.length))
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
      if (written || draft.sent) this.write(kept, draft.id, JSON.stringify(draft))
      else this.erase(kept, draft.id)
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
    this.safely((kept) => this.erase(kept, id))
    this.tell()
  }

  /** Another tab changed an entry of the storage. */
  changed(name: string, json: string | null) {
    const ours = name.startsWith(this.prefix)
    const id = ours ? name.slice(this.prefix.length) : [...this.behind.keys()].find((it) => this.behind.get(it) === name)
    if (id === undefined) return
    // Another tab took it over, or it's gone.
    if (ours || json === null) this.behind.delete(id)
    const draft = json === null ? null : readDraft(id, json)
    if (draft) this.all.set(id, draft)
    else if (!this.all.delete(id)) return
    this.tell()
  }

  /** Takes over an entry with a former name. What isn't a draft, or is another one by now, stays there. */
  private takeOver(kept: Kept, name: string, id: string) {
    const json = kept.getItem(name)
    const draft = json === null ? null : readDraft(id, json)
    if (json === null || !draft) return
    if (kept.getItem(this.prefix + id) !== null) {
      if (this.all.get(id)?.body === draft.body) kept.removeItem(name)
      return
    }
    this.all.set(id, draft)
    this.behind.set(id, name)
    this.safely(() => this.write(kept, id, json))
    this.tell()
  }

  /** Without room for a second entry, a draft stays in the one it was in. */
  private write(kept: Kept, id: string, json: string) {
    const former = this.behind.get(id)
    try {
      kept.setItem(this.prefix + id, json)
    } catch (err) {
      if (former === undefined) throw err
      kept.setItem(former, json)
      return
    }
    this.leave(kept, id)
  }

  private erase(kept: Kept, id: string) {
    kept.removeItem(this.prefix + id)
    this.leave(kept, id)
  }

  private leave(kept: Kept, id: string) {
    const former = this.behind.get(id)
    if (former === undefined) return
    kept.removeItem(former)
    this.behind.delete(id)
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
