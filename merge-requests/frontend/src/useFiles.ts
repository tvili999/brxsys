import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { ChangedFile } from './contract'
import { elementId, prepareFiles, readingLine } from './files'

/** The changed files of a merge request: which are folded, which one is being read, and going to one. */
export function useFiles(files: ChangedFile[]) {
  const { items, tree } = useMemo(() => prepareFiles(files), [files])
  /** What the user folded and unfolded, by the files' ids. */
  const [folds, setFolds] = useState<ReadonlyMap<string, boolean>>(new Map())
  const [reading, setReading] = useState(0)
  /** The file to go to, once it's unfolded. A new object each time, as one can be picked twice. */
  const [target, setTarget] = useState<{ at: number } | null>(null)
  /** The element with the files' elements in it. */
  const list = useRef<HTMLDivElement>(null)
  /** Where the page was scrolled to for the picked file, which stays the one being read until the user
   * scrolls on. The page's end can keep it from getting to the top. */
  const settled = useRef<number | null>(null)

  const setFolded = useCallback((id: string, folded: boolean) => {
    // Folding a file from its middle: what's after it would jump to where the user is.
    const element = document.getElementById(elementId(id))
    if (folded && element && element.getBoundingClientRect().top < 0) scrollToElement(element)
    setFolds((now) => new Map(now).set(id, folded))
  }, [])

  const pick = useCallback(
    (at: number) => {
      const item = items[at]
      if (!item) return
      setFolds((now) => new Map(now).set(item.id, false))
      setTarget({ at })
    },
    [items],
  )

  useLayoutEffect(() => {
    const element = target && list.current?.children[target.at]
    if (!element) return
    scrollToElement(element)
    settled.current = window.scrollY
    setReading(target.at)
  }, [target])

  useEffect(() => {
    let frame = 0
    const look = () => {
      frame = 0
      const elements = list.current?.children
      if (!elements?.length) return
      if (settled.current !== null && Math.abs(window.scrollY - settled.current) < 2) return
      settled.current = null
      const scrollable = document.documentElement.scrollHeight - window.innerHeight
      setReading(lastAbove(elements, readingLine(window.scrollY, scrollable, window.innerHeight)))
    }
    const onScroll = () => {
      frame ||= requestAnimationFrame(look)
    }
    look()
    window.addEventListener('scroll', onScroll, { passive: true })
    window.addEventListener('resize', onScroll)
    return () => {
      cancelAnimationFrame(frame)
      window.removeEventListener('scroll', onScroll)
      window.removeEventListener('resize', onScroll)
    }
  }, [items])

  return { items, tree, folds, reading: Math.min(reading, items.length - 1), list, setFolded, pick }
}

export type FilesView = ReturnType<typeof useFiles>

/** Only this page scrolls, not the one around the frame, as `scrollIntoView` would do. */
function scrollToElement(element: Element) {
  window.scrollTo(0, window.scrollY + element.getBoundingClientRect().top)
}

/** The last of the elements, which are under each other, that starts above the line. */
function lastAbove(elements: HTMLCollection, line: number): number {
  let from = 0
  let to = elements.length - 1
  while (from < to) {
    const middle = Math.ceil((from + to) / 2)
    if (elements[middle].getBoundingClientRect().top <= line) from = middle
    else to = middle - 1
  }
  return from
}
