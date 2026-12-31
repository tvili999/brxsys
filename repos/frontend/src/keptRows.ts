import { useCallback, useLayoutEffect, useRef, useSyncExternalStore } from 'react'
import type { ReviewList } from './reviewList'

type Tops = ReadonlyMap<string, number>

export function shiftOf(before: Tops, now: Tops): number {
  const shifts = [...before].flatMap(([key, top]) => (now.has(key) ? [now.get(key)! - top] : [])).sort((a, b) => a - b)
  return shifts[Math.floor(shifts.length / 2)] ?? 0
}

function topsIn(rows: HTMLElement | null, isWanted: (key: string, box: DOMRect) => boolean): Tops {
  const tops = new Map<string, number>()
  for (const row of rows?.children ?? []) {
    const key = (row as HTMLElement).dataset.address
    const box = row.getBoundingClientRect()
    if (key !== undefined && isWanted(key, box)) tops.set(key, box.top)
  }
  return tops
}

const isInSight = (_key: string, { top, bottom }: DOMRect) => bottom > 0 && top < window.innerHeight

export function useKeptRows(list: ReviewList) {
  const rows = useRef<HTMLUListElement>(null)
  const before = useRef<Tops | null>(null)
  const subscribe = useCallback(
    (listener: () => void) =>
      list.subscribe(() => {
        if (window.scrollY >= 1) before.current ??= topsIn(rows.current, isInSight)
        listener()
      }),
    [list],
  )
  const state = useSyncExternalStore(subscribe, list.snapshot)
  const wasRefreshing = useRef(false)
  useLayoutEffect(() => {
    const seen = before.current
    if (seen && wasRefreshing.current) {
      const shift = shiftOf(
        seen,
        topsIn(rows.current, (key) => seen.has(key)),
      )
      if (Math.abs(shift) >= 1) window.scrollBy(0, shift)
    }
    before.current = null
    wasRefreshing.current = state.step === 'refreshing'
  })
  return { rows, state }
}
