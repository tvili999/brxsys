import { useLayoutEffect } from 'react'
import { ROW_PX } from './Lines'

/** Where something that's being read was: its distance from the window's top, and how to find it again. */
type Anchor = { top: number; find: () => number | null }

let anchor: Anchor | null = null

const topOf = (element: Element | null) => (element?.isConnected ? element.getBoundingClientRect().top : null)

/** Where a row of a file is, also when it isn't drawn. */
export function topOfRow(file: Element, row: number): number | null {
  for (const part of file.querySelectorAll<HTMLElement>('.lines-part')) {
    const from = Number(part.dataset.from)
    if (from <= row && row < from + Number(part.dataset.rows)) return part.getBoundingClientRect().top + (row - from) * ROW_PX
  }
  return null
}

/** Rows are drawn anew when something comes between them, so they're found by their number. */
function rowAnchor(part: HTMLElement, y: number): Anchor {
  const file = part.closest('.file')!
  const row = Number(part.dataset.from) + Math.floor((y - part.getBoundingClientRect().top) / ROW_PX)
  const find = () => topOfRow(file, row)
  return { top: find() ?? y, find }
}

function pickAnchor(): Anchor | null {
  // What's being written comes first, then what's being read.
  const writing = document.activeElement?.closest('.writer')
  if (writing?.closest('.write-sheet')) {
    // The sheet stays where it is, over its lines.
    const row = document.querySelector('.line--picked')
    const part = row?.closest<HTMLElement>('.lines-part')
    if (row && part) return rowAnchor(part, row.getBoundingClientRect().top + 1)
  } else if (writing) {
    const { top, bottom } = writing.getBoundingClientRect()
    if (bottom > 0 && top < window.innerHeight) return { top, find: () => topOf(writing) }
  }
  // At the top nothing is being read yet, and what's there should stay in sight.
  if (window.scrollY < 1) return null
  for (const share of [0.2, 0.35, 0.5, 0.7]) {
    const y = window.innerHeight * share
    const element = document.elementFromPoint(window.innerWidth * 0.65, y)
    const part = element?.closest<HTMLElement>('.lines-part')
    if (part) return rowAnchor(part, y)
    const block = element?.closest('.comment, .thread, .file-head')
    if (block && !block.matches('.file-head')) return { top: block.getBoundingClientRect().top, find: () => topOf(block) }
  }
  return null
}

/** Remembers what's being read, before something comes or goes that the user didn't ask for. */
export function rememberPlace() {
  anchor ??= pickAnchor()
}

/** After it was drawn, scrolls so that what's being read is where it was. */
export function useKeptPlace() {
  useLayoutEffect(() => {
    const top = anchor?.find() ?? null
    if (anchor && top !== null && Math.abs(top - anchor.top) >= 1) window.scrollBy(0, top - anchor.top)
    anchor = null
  })
}
