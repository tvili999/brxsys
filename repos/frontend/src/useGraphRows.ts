import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { flushSync } from 'react-dom'
import type { Graph } from './graph'
import type { Sizes } from './graphDrawing'
import { rangeIn, topOf, whatIsRead, type Places } from './graphPlaces'
import type { Row } from './lanes'
import { NEAR_PX } from './near'

const NO_ROWS: Row[] = []
const LOOK_AGAIN_AFTER_PX = 500
const EDGE_ROWS = 2

type Drawn = { ids: string[]; places: Places; listTop: number }

const topInPage = (element: Element) => element.getBoundingClientRect().top + window.scrollY

export function useGraphRows(graph: Graph, { rowPx }: Sizes, opensInPlace: boolean) {
  const list = useRef<HTMLDivElement>(null)
  const drawn = useRef<Drawn | null>(null)
  const scrolled = useRef<number | null>(null)
  const kept = useRef<string | null>(null)
  const measured = useRef(graph.gap)
  const [gap, setGap] = useState(graph.gap)
  const [near, setNear] = useState({ top: -NEAR_PX, bottom: 2 * NEAR_PX })

  const subscribe = useCallback(
    (listener: () => void) =>
      graph.subscribe(() => {
        scrolled.current ??= window.scrollY
        listener()
      }),
    [graph],
  )
  const state = useSyncExternalStore(subscribe, graph.snapshot)
  const [active, setActive] = useState(state.opened)
  const rows = state.rows ?? NO_ROWS
  const ids = useMemo(() => rows.map(({ commit }) => commit.id), [rows])
  const openedAt = opensInPlace && state.opened !== null ? ids.indexOf(state.opened) : -1
  const activeAt = Math.max(0, active === null ? 0 : ids.indexOf(active))
  const places = useMemo(() => ({ count: ids.length, rowPx, openedAt, gap: openedAt < 0 ? 0 : gap }), [ids, rowPx, openedAt, gap])

  const look = useCallback(() => {
    if (!list.current) return
    const { top } = list.current.getBoundingClientRect()
    const step = (px: number) => Math.round(px / LOOK_AGAIN_AFTER_PX) * LOOK_AGAIN_AFTER_PX
    const next = { top: step(-top - NEAR_PX), bottom: step(window.innerHeight - top + NEAR_PX) }
    setNear((now) => (now.top === next.top && now.bottom === next.bottom ? now : next))
  }, [])

  const measure = useCallback(
    (px: number) => {
      if (measured.current === px) return
      measured.current = px
      graph.rememberGap(px)
      scrolled.current ??= window.scrollY
      setGap(px)
    },
    [graph],
  )

  useLayoutEffect(() => {
    if (!list.current || (openedAt >= 0 && measured.current !== gap)) return
    const before = drawn.current
    const from = scrolled.current ?? window.scrollY
    const listTop = topInPage(list.current)
    if (before && (before.places !== places || before.ids !== ids || before.listTop !== listTop)) {
      const isLeft = (id: string) => ids.includes(id)
      const wasToggled = kept.current !== null && isLeft(kept.current)
      const read = wasToggled ? kept.current : whatIsRead({ ...before, listTop: before.listTop - from }, window.innerHeight, isLeft)
      if (read !== null) {
        const top = listTop + topOf(places, ids.indexOf(read))
        const same = from + top - (before.listTop + topOf(before.places, before.ids.indexOf(read)))
        const wanted = wasToggled ? Math.min(same, top) : same
        if (Math.abs(wanted - window.scrollY) >= 1) window.scrollTo(0, wanted)
      }
    }
    kept.current = null
    scrolled.current = null
    drawn.current = { ids, places, listTop }
    look()
  })

  useLayoutEffect(() => {
    window.scrollTo(0, graph.scrolledTo)
    look()
    window.addEventListener('scroll', look, { passive: true })
    window.addEventListener('resize', look)
    return () => {
      graph.scrolledTo = window.scrollY
      window.removeEventListener('scroll', look)
      window.removeEventListener('resize', look)
    }
  }, [graph, look])

  const focusRow = useCallback((id: string) => {
    list.current?.querySelector<HTMLElement>(`[data-commit="${CSS.escape(id)}"] .graph-title`)?.focus({ preventScroll: true })
  }, [])

  const toggle = useCallback(
    (id: string) => {
      kept.current = id
      flushSync(() => {
        setActive(id)
        graph.toggle(id)
      })
      focusRow(id)
    },
    [graph, focusRow],
  )

  const close = useCallback(() => {
    const { opened } = graph.snapshot()
    if (opened !== null) toggle(opened)
  }, [graph, toggle])

  const showRow = useCallback(
    (index: number) => {
      if (!list.current) return
      const top = list.current.getBoundingClientRect().top + topOf(places, index)
      const [first, last] = [EDGE_ROWS * rowPx, window.innerHeight - (EDGE_ROWS + 1) * rowPx]
      if (top < first) window.scrollBy(0, top - first)
      else if (top > last) window.scrollBy(0, top - last)
    },
    [places, rowPx],
  )

  const step = (by: 1 | -1) => {
    const next = activeAt + by
    if (next < 0 || next >= ids.length) return
    flushSync(() => setActive(ids[next]))
    showRow(next)
    focusRow(ids[next])
  }

  const { current } = state.search
  const latestShowRow = useRef<(id: string) => void>(() => {})
  useEffect(() => {
    latestShowRow.current = (id) => showRow(ids.indexOf(id))
  })
  useEffect(() => {
    if (current !== null) latestShowRow.current(current)
  }, [current])

  const { from, to } = rangeIn(places, near.top, near.bottom)
  const apart = [activeAt, openedAt].filter((index) => index >= 0 && index < ids.length && (index < from || index >= to))
  const shown = [...new Set([...apart, ...Array.from({ length: to - from }, (_, at) => from + at)])].sort((a, b) => a - b)
  return { list, state, rows, places, shown, range: { from, to }, activeAt, step, toggle, close, measure }
}

export type GraphRows = ReturnType<typeof useGraphRows>
