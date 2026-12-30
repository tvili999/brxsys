export type Places = { count: number; rowPx: number; openedAt: number; gap: number }

export type Range = { from: number; to: number }

const isUnderTheOpened = ({ openedAt }: Places, index: number) => openedAt >= 0 && index > openedAt

export const topOf = (places: Places, index: number) => index * places.rowPx + (isUnderTheOpened(places, index) ? places.gap : 0)

export const heightOf = (places: Places) => topOf(places, places.count)

export function rowAt(places: Places, y: number): number {
  const { count, rowPx, openedAt, gap } = places
  const under = openedAt < 0 ? Infinity : (openedAt + 1) * rowPx
  const index = y < under ? Math.floor(y / rowPx) : Math.max(openedAt, Math.floor((y - gap) / rowPx))
  return Math.min(Math.max(index, 0), count - 1)
}

export function rangeIn(places: Places, top: number, bottom: number): Range {
  if (places.count === 0) return { from: 0, to: 0 }
  return { from: rowAt(places, top), to: rowAt(places, bottom) + 1 }
}

export type Seen = { ids: string[]; places: Places; listTop: number }

export function whatIsRead({ ids, places, listTop }: Seen, windowHeight: number, isLeft: (id: string) => boolean): string | null {
  const { openedAt, rowPx, gap, count } = places
  if (openedAt >= 0 && isLeft(ids[openedAt])) {
    const top = listTop + topOf(places, openedAt)
    if (top + rowPx + gap > 0 && top < windowHeight) return ids[openedAt]
  }
  if (count === 0 || listTop > 0) return null
  const { from, to } = rangeIn(places, -listTop, windowHeight - listTop)
  return ids.slice(from, to).find(isLeft) ?? null
}
