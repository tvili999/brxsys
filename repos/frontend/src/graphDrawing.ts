import type { Color, Row } from './lanes'

export type Sizes = { rowPx: number; lanePx: number; sidePx: number }

export type Dot = { id: string; x: number; y: number; color: Color; isMerge: boolean }

export type Drawing = { height: number; paths: { color: Color; path: string }[]; dots: Dot[] }

export const laneAt = ({ lanePx, sidePx }: Sizes, lane: number) => sidePx + lane * lanePx

export const widthOf = ({ lanePx, sidePx }: Sizes, lanes: number) => 2 * sidePx + Math.max(0, lanes - 1) * lanePx

type Stroke = { color: Color; from: number; to: number }

export function drawRows(rows: Row[], sizes: Sizes, openedAt: number, gap: number): Drawing {
  const byColor = new Map<Color, string>()
  const going: (Stroke | undefined)[] = []
  const dots: Dot[] = []
  const draw = (color: Color, path: string) => byColor.set(color, (byColor.get(color) ?? '') + path)
  const end = (lane: number) => {
    const stroke = going[lane]
    if (stroke) draw(stroke.color, `M${laneAt(sizes, lane)} ${stroke.from}V${stroke.to}`)
    going[lane] = undefined
  }
  const goDown = (lane: number, color: Color, from: number, to: number) => {
    const stroke = going[lane]
    if (stroke?.to === from && stroke.color === color) stroke.to = to
    else {
      end(lane)
      going[lane] = { color, from, to }
    }
  }
  const curve = (color: Color, fromLane: number, from: number, toLane: number, to: number) => {
    const [x, toX, middle] = [laneAt(sizes, fromLane), laneAt(sizes, toLane), (from + to) / 2]
    draw(color, `M${x} ${from}C${x} ${middle} ${toX} ${middle} ${toX} ${to}`)
  }

  let top = 0
  rows.forEach((row, index) => {
    const middle = top + sizes.rowPx / 2
    const bottom = top + sizes.rowPx
    row.above.forEach((color, lane) => {
      if (color === null) return
      if (row.joining.includes(lane)) curve(color, lane, top, row.lane, middle)
      else goDown(lane, color, top, lane === row.lane ? middle : bottom)
    })
    const own = row.below[row.lane]
    if (own) goDown(row.lane, own, middle, bottom)
    for (const lane of row.leaving) curve(row.below[lane]!, row.lane, middle, lane, bottom)
    dots.push({ id: row.commit.id, x: laneAt(sizes, row.lane), y: middle, color: row.color, isMerge: row.commit.parents.length > 1 })
    top = bottom
    if (index !== openedAt) return
    row.below.forEach((color, lane) => {
      if (color !== null) goDown(lane, color, bottom, bottom + gap)
    })
    top += gap
  })
  going.forEach((_, lane) => end(lane))
  return { height: top, paths: [...byColor].map(([color, path]) => ({ color, path })), dots }
}
