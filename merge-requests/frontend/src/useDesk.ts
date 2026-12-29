import { createContext, use, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { readFiles, type Review } from './contract'
import type { Line } from './diff'
import { ask, type At, type Discussion, type Place } from './discussions'
import { Drafts, type Draft, type Kept } from './drafts'
import { prepareFiles, type Item } from './files'
import { Grouping } from './grouped'
import { rememberPlace } from './keepPlace'
import { between, placeOf, rangeOf, samePlace, type Range } from './places'
import { session } from './session'
import { statusOf, Talk, type Status } from './talk'
import { ASK_AGAIN_MS, useWhileVisible } from './useWhileVisible'

/** What every comment on the page needs. */
export type Desk = {
  talk: Talk
  drafts: Drafts
  /** The service's name. */
  service: string
  /** The name the user's comments are posted under. Null while it isn't known. */
  me: string | null
  mayComment: boolean
  mayResolve: boolean
  base: string
  /** The draft of a new discussion that's open. */
  writing: string | null
  write: (id: string | null) => void
  isFolded: (discussion: Discussion) => boolean
  fold: (id: string, folded: boolean) => void
  /** The lines of a place in an older version. Null when they can't be had. */
  oldLines: (place: Place) => Promise<Line[] | null>
  connect: (page: string) => void
  /** Whether a new discussion is written in a sheet instead of at its place. */
  sheet: boolean
}

export const DeskContext = createContext<Desk | null>(null)

export function useDesk(): Desk {
  const desk = use(DeskContext)
  if (!desk) throw new Error('there are no discussions here')
  return desk
}

function browserStorage(): Kept | null {
  try {
    return window.localStorage
  } catch {
    return null
  }
}

function openTalk(at: At, url: string) {
  const state = session.getState()
  const user = state.status === 'ready' ? state.grant.user.id : 0
  const drafts = new Drafts(browserStorage(), `brxsys.merge-requests.draft:${user}:${at.provider.pkg}:${url}:`)
  return { drafts, talk: new Talk(at, drafts) }
}

/** The discussions of the shown changes: where each is, and writing new ones. */
export function useTalk({ at, review, items, connect, sheet }: { at: At; review: Review; items: Item[]; connect: (page: string) => void; sheet: boolean }) {
  const { url, version } = review
  const { talk, drafts } = useMemo(() => openTalk(at, url), [at, url])
  const has = at.provider.discussions
  const subscribe = useCallback(
    (listener: () => void) =>
      talk.subscribe(() => {
        rememberPlace()
        listener()
      }),
    [talk],
  )
  const { list, problem } = useSyncExternalStore(subscribe, talk.snapshot)
  const written = useSyncExternalStore(drafts.subscribe, drafts.list)

  // Also when other changes are shown: the places are in those then.
  useEffect(() => {
    if (!has) return
    talk.start()
    return () => talk.stop()
  }, [talk, has, version])
  useWhileVisible(ASK_AGAIN_MS, () => (has ? talk.refresh() : null))
  useEffect(() => {
    const follow = ({ key, newValue }: StorageEvent) => key !== null && drafts.changed(key, newValue)
    window.addEventListener('storage', follow)
    return () => window.removeEventListener('storage', follow)
  }, [drafts])

  const grouping = useMemo(() => new Grouping(version), [version])
  const grouped = useMemo(() => grouping.group(items, list?.discussions ?? null, written), [grouping, items, list, written])

  const [writing, setWriting] = useState<string | null>(null)
  /** The same, already before it's drawn. */
  const open = useRef<string | null>(null)
  /** The row the user picked first, which stays in when they pick more. */
  const anchor = useRef<{ draft: string; file: string; row: number } | null>(null)

  const write = useCallback(
    (id: string | null) => {
      const before = open.current
      open.current = id
      setWriting(id)
      // Nothing was written in it.
      if (before !== null && before !== id && !drafts.get(before)?.body.trim()) drafts.remove(before)
    },
    [drafts],
  )
  const begin = useCallback(
    (place: Place | null): string => {
      const there = drafts.list().find((draft) => draft.kind === 'start' && !draft.sent && samePlace(draft.place, place))
      const id = there?.id ?? crypto.randomUUID()
      if (!there) drafts.put({ id, kind: 'start', place, discussion: null, comment: null, body: '', sent: null })
      write(id)
      return id
    },
    [drafts, write],
  )
  const latest = useRef(items)
  useEffect(() => {
    latest.current = items
  })
  /** Picks rows of a file to comment on. `more` takes those up to the row into what's picked. */
  const pick = useCallback(
    (file: string, { from, to }: Range, row: number, more: boolean) => {
      const item = latest.current.find(({ id }) => id === file)
      if (!item) return
      const first = anchor.current
      const draft = open.current === null ? null : drafts.get(open.current)
      const goesOn = first && draft && first.draft === draft.id && first.file === file && draft.place?.version === version
      if (more && goesOn) {
        drafts.put({ ...draft, place: placeOf(item, version, between(item.lines, first.row, row)) })
        return
      }
      const id = begin(placeOf(item, version, { from, to }))
      anchor.current = { draft: id, file, row: from }
    },
    [drafts, begin, version],
  )

  const [folds, setFolds] = useState<ReadonlyMap<string, boolean>>(new Map())
  /** How each was when it first came: one that someone resolves doesn't fold while it's being read. */
  const first = useRef(new Map<string, boolean>())
  const isFolded = useCallback(
    ({ id, resolved }: Discussion) => {
      if (!first.current.has(id)) first.current.set(id, resolved)
      return folds.get(id) ?? first.current.get(id)!
    },
    [folds],
  )
  const fold = useCallback((id: string, folded: boolean) => setFolds((now) => new Map(now).set(id, folded)), [])

  const versions = useRef(new Map<string, Promise<Item[] | null>>())
  const oldLines = useCallback(
    async (place: Place) => {
      let files = versions.current.get(place.version)
      if (!files) {
        files = ask(at, 'files', readFiles, undefined, { version: place.version }).then((answer) => {
          if (answer.ok) return answer.value.version === place.version ? prepareFiles(answer.value.files).items : null
          versions.current.delete(place.version)
          return null
        })
        versions.current.set(place.version, files)
      }
      const item = (await files)?.find(({ file }) => file.new_path === place.new_path)
      const range = item && rangeOf(item.lines, place)
      return range ? item.lines.slice(range.from, range.to + 1) : null
    },
    [at],
  )

  const { me = null, base = '' } = list ?? {}
  const { comment: mayComment = false, resolve: mayResolve = false } = list?.may ?? {}
  const service = at.provider.name || at.provider.pkg
  const desk = useMemo<Desk>(
    () => ({ talk, drafts, service, me, mayComment, mayResolve, base, writing, write, isFolded, fold, oldLines, connect, sheet }),
    [talk, drafts, service, me, mayComment, mayResolve, base, writing, write, isFolded, fold, oldLines, connect, sheet],
  )
  return { has, desk, grouped, problem, loaded: list !== null, whyNot: list?.why_not ?? null, begin, pick }
}

export type TalkView = ReturnType<typeof useTalk>

/** The draft of an answer in a discussion or of a comment's new text. */
export function useDraftOf(kind: 'reply' | 'edit', discussion: string, comment: string | null = null): Draft | null {
  const { drafts } = useDesk()
  return useSyncExternalStore(
    drafts.subscribe,
    () => drafts.list().find((draft) => draft.kind === kind && draft.discussion === discussion && (kind === 'reply' || draft.comment === comment)) ?? null,
  )
}

export function useDraft(id: string): Draft | null {
  const { drafts } = useDesk()
  return useSyncExternalStore(drafts.subscribe, () => drafts.get(id))
}

/** How it stands with a draft that was sent. */
export function useStatus(draft: Draft | null): Status | null {
  const { talk } = useDesk()
  return useSyncExternalStore(talk.subscribe, () => draft && statusOf(talk.snapshot(), draft))
}

/** Goes back to the discussion for the keyboard, once the button or field that had the focus is gone. */
export function focusThread(id: string) {
  requestAnimationFrame(() => {
    if (document.activeElement === document.body) document.getElementById(`thread:${id}`)?.focus({ preventScroll: true })
  })
}
