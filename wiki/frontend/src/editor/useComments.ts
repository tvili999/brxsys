import type { EditorState } from 'prosemirror-state'
import type { EditorView } from 'prosemirror-view'
import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react'
import { api, type Thread } from '../api'
import { isExact, locate, MAX_QUOTE, PageText, sameAnchor, type Anchor } from '../comments/anchor'
import type { Places } from '../comments/stack'
import { changeMarks, rangesIn, topAt, type ThreadKey } from './comments'

export type CommentProps = {
  page: number
  /** The open threads; null until they're loaded. */
  threads: Thread[] | null
  active: ThreadKey | null
  /** The page's version when the text shown is what's saved, else null. */
  saved: number | null
  onActivate: (thread: ThreadKey | null) => void
  /** Text was picked to start a thread on. */
  onStart: () => void
  /** Where the threads' texts are, each time that changes. */
  onPlaced: (places: Places) => void
}

/** How long after typing a text that's gone is looked for, and after a save the texts' places are kept, in ms. */
const LOOK_MS = 400
const KEEP_MS = 300
/** Another person's or a session's change is first left to whoever made it. */
const KEEP_THEIRS_MS = 5000

const originalOf = (thread: Thread): Anchor => ({
  quote: thread.original_quote,
  prefix: thread.original_prefix,
  suffix: thread.original_suffix,
  position: thread.position,
})

/** The threads' texts as they are in the view now. */
function anchorsIn(state: EditorState, text = new PageText(state.doc)): Map<ThreadKey, Anchor> {
  const anchors = new Map<ThreadKey, Anchor>()
  for (const [thread, range] of rangesIn(state)) {
    const at = range && text.within(range)
    if (at) anchors.set(thread, text.anchorOf(at))
  }
  return anchors
}

const samePlaces = (a: Places, b: Places) =>
  a.size === b.size && [...a].every(([thread, place]) => b.has(thread) && b.get(thread)?.top === place?.top && b.get(thread)?.from === place?.from)

/**
 * Keeps the threads on their texts: finds them when the page is opened, follows them through the
 * changes, and has the wiki remember where they are.
 */
export function useComments(view: EditorView | null, state: EditorState | null, typed: RefObject<boolean>, { page, threads, active, saved, onPlaced }: CommentProps) {
  /** What was remembered since the threads were loaded. */
  const kept = useRef(new WeakMap<Thread, Anchor>())
  const placed = useRef<Places>(new Map())
  const doc = state?.doc

  const anchorsOf = (thread: Thread): Anchor[] => [kept.current.get(thread) ?? thread, originalOf(thread)]
  const latest = useRef({ threads, anchorsOf, onPlaced })
  latest.current = { threads, anchorsOf, onPlaced }

  useEffect(() => {
    if (!view || !threads) return
    const known = rangesIn(view.state)
    const added = threads.filter(({ id }) => !known.has(id))
    const drop = [...known.keys()].filter((key) => key !== 'new' && !threads.some(({ id }) => id === key))
    if (!added.length && !drop.length) return
    const text = new PageText(view.state.doc)
    changeMarks(view, {
      set: added.map((thread) => {
        const found = locate(text.text, latest.current.anchorsOf(thread))
        return [thread.id, found && text.inDocument(found)]
      }),
      drop,
    })
  }, [view, threads])

  useEffect(() => {
    if (view) changeMarks(view, { active })
  }, [view, active])

  // A text that's gone may come back: it was cut and pasted, or the change was undone.
  useEffect(() => {
    if (!view || !doc || !threads) return
    const timer = window.setTimeout(() => {
      const ranges = rangesIn(view.state)
      const lost = threads.filter(({ id }) => ranges.get(id) === null)
      if (!lost.length) return
      const text = new PageText(view.state.doc)
      const set = lost.flatMap((thread): [ThreadKey, { from: number; to: number }][] => {
        const found = locate(text.text, latest.current.anchorsOf(thread))
        return found ? [[thread.id, text.inDocument(found)]] : []
      })
      if (set.length) changeMarks(view, { set })
    }, LOOK_MS)
    return () => window.clearTimeout(timer)
  }, [view, doc, threads])

  useEffect(() => {
    if (!view || !doc || !threads?.length || saved === null) return
    const mine = typed.current
    const keep = async () => {
      const text = new PageText(view.state.doc)
      const now = anchorsIn(view.state, text)
      const changed = (list: Thread[]) =>
        list.flatMap((thread) => {
          const anchor = now.get(thread.id)
          const before = kept.current.get(thread) ?? thread
          if (!anchor || anchor.quote.length > MAX_QUOTE) return []
          return (mine ? sameAnchor(anchor, before) : isExact(text.text, before)) ? [] : [{ thread, anchor }]
        })
      let news = changed(threads)
      if (news.length && !mine) {
        const fresh = new Map((await api.threads(page)).map((thread) => [thread.id, thread]))
        news = news.filter(({ thread }) => fresh.has(thread.id) && !isExact(text.text, fresh.get(thread.id)!))
      }
      if (!news.length) return
      await api.follow(
        page,
        saved,
        news.map(({ thread, anchor: { quote, prefix, suffix, position } }) => ({ thread_id: thread.id, quote, prefix, suffix, position })),
      )
      for (const { thread, anchor } of news) kept.current.set(thread, anchor)
    }
    // When it can't be, or the page changed again, the texts are found by what was remembered before.
    const timer = window.setTimeout(() => void keep().catch(() => {}), mine ? KEEP_MS : KEEP_THEIRS_MS)
    return () => window.clearTimeout(timer)
  }, [view, doc, threads, saved, page, typed])

  // Measured with every change, and when something else moves the text (an image that loaded, the title).
  useLayoutEffect(() => {
    const body = view?.dom.closest('.wk-body')
    if (!view || !body) return
    const measure = () => {
      if (view.isDestroyed) return
      const { top } = body.getBoundingClientRect()
      const places: Places = new Map()
      for (const [thread, range] of rangesIn(view.state)) {
        places.set(thread, range && { from: range.from, top: Math.round(topAt(view, range.from) - top) })
      }
      if (samePlaces(places, placed.current)) return
      placed.current = places
      latest.current.onPlaced(places)
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(view.dom)
    const article = view.dom.closest('.wk-doc')
    if (article) observer.observe(article)
    return () => observer.disconnect()
  }, [view, state])

  /** Makes a change that came from elsewhere, and finds the texts it touched again. */
  const through = (change: () => void) => {
    if (!view) return change()
    const before = anchorsIn(view.state)
    change()
    if (!before.size) return
    const text = new PageText(view.state.doc)
    const ranges = rangesIn(view.state)
    const set: [ThreadKey, { from: number; to: number } | null][] = []
    for (const [key, anchor] of before) {
      const range = ranges.get(key)
      const at = range && text.within(range)
      if (at && text.text.slice(at.from, at.to) === anchor.quote) continue
      const thread = latest.current.threads?.find(({ id }) => id === key)
      const found = locate(text.text, thread ? [anchor, originalOf(thread)] : [anchor])
      set.push([key, found && text.inDocument(found)])
    }
    if (set.length) changeMarks(view, { set })
  }
  return { through }
}
