import { api, ApiError } from './api'
import { PageDraft, type Base, type Text } from './draft'
import { session } from './session'

/**
 * The pages opened since this page was loaded. A draft outlives its view, so text typed just
 * before going to another page is still saved, and still there if it can't be. For a reload,
 * unsaved text is also kept in this tab's session storage.
 */
const drafts = new Map<number, PageDraft>()
const listeners = new Set<() => void>()

const KEY = 'wiki.draft.'
type Kept = { user: string; base: Base; text: Text }

const me = () => {
  const state = session.getState()
  return state.status === 'ready' ? state.grant.user.username : null
}

function readKept(id: number): Kept | null {
  try {
    const kept = JSON.parse(sessionStorage.getItem(KEY + id) ?? 'null') as Kept | null
    // Someone else signed in in the same tab: not theirs to save.
    return kept && kept.user === me() ? kept : null
  } catch {
    return null
  }
}

function keep(id: number, kept: { base: Base; text: Text } | null) {
  try {
    if (kept) sessionStorage.setItem(KEY + id, JSON.stringify({ user: me(), ...kept }))
    else sessionStorage.removeItem(KEY + id)
  } catch {
    // Full or turned off: only a reload before the save would lose it, and the browser asks first.
  }
}

function add(id: number, base: Base, text: Text): PageDraft {
  const draft = new PageDraft(id, base, text, { save: api.save, keep })
  draft.subscribe(notify)
  drafts.set(id, draft)
  notify()
  return draft
}

/** The unsaved ones as last told, compared so a keystroke doesn't render who only needs these. */
let stuck: PageDraft[] = []
function notify() {
  const now = [...drafts.values()].filter((draft) => ['conflict', 'deleted', 'failed'].includes(draft.getState().status) && draft.unsaved)
  if (now.length === stuck.length && now.every((draft, index) => draft === stuck[index])) return
  stuck = now
  for (const listener of listeners) listener()
}

/** The pages whose text can't be saved without the person. */
export const getStuck = () => stuck
export const subscribeStuck = (listener: () => void) => {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export const getDraft = (id: number) => drafts.get(id)

/** Loads a page, or brings the opened one up to date. Fails when there's none, unless unsaved text
 * of it is left. */
export async function openDraft(id: number): Promise<PageDraft> {
  try {
    const page = await api.page(id)
    const { version, title, content } = page
    const base = { version, title, content }
    const kept = drafts.has(id) ? null : readKept(id)
    const draft = drafts.get(id) ?? add(id, kept?.base ?? base, kept?.text ?? base)
    draft.incoming(page)
    return draft
  } catch (err) {
    if (!(err instanceof ApiError) || err.status !== 404) throw err
    const kept = readKept(id)
    const draft = drafts.get(id) ?? (kept && add(id, kept.base, kept.text))
    if (!draft) throw err
    draft.gone()
    return draft
  }
}

/** Forgets a page with whatever is unsaved of it. */
export function dropDraft(id: number) {
  drafts.delete(id)
  keep(id, null)
  notify()
}

/** Opens what a reload left unsaved, so it's saved now. */
export function resumeDrafts() {
  try {
    for (const key of Object.keys(sessionStorage)) {
      const id = key.startsWith(KEY) ? Number(key.slice(KEY.length)) : 0
      if (id && readKept(id)) openDraft(id).catch(() => {})
    }
  } catch {
    // No session storage, nothing kept.
  }
}

/** Brings up to date every page with unsaved text, e.g. after missing changes. */
export function refreshUnsaved() {
  for (const draft of drafts.values()) if (draft.unsaved) openDraft(draft.id).catch(() => {})
}

export const anyUnsaved = () => [...drafts.values()].some((draft) => draft.unsaved)

/** Saves everything that's waiting, e.g. when the page is hidden. */
export function flushDrafts() {
  for (const draft of drafts.values()) void draft.flush()
}
