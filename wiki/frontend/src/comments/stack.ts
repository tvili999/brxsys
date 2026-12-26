import type { ThreadKey } from '../editor/comments'

/** Where each thread's text is: in the document, and on the page from its top. Null when it's gone. */
export type Places = Map<ThreadKey, { from: number; top: number } | null>

/** The gap between two threads. */
const GAP = 14

type Card = { top: number; height: number }

/**
 * Where the threads go beside the page, those higher up first: each at its text, or below the one before
 * it. The active one stays at its text when those before it can move up for that.
 */
export function stack(cards: Card[], active = -1): number[] {
  const tops: number[] = []
  let end = 0
  /** How far up the active one can go: to where all before it are at the top. */
  let least = 0
  cards.forEach(({ top, height }, index) => {
    const at = index === active ? Math.max(top, least) : Math.max(top, end)
    tops.push(at)
    end = at + height + GAP
    least += height + GAP
  })
  for (let index = active - 1; index >= 0; index--) {
    tops[index] = Math.min(tops[index], tops[index + 1] - cards[index].height - GAP)
  }
  return tops
}
