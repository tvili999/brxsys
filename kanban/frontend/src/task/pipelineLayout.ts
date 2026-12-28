import type { RunPipelineNode } from '../api'
import { isStep } from '../pipeline'

type Size = { width: number; height: number }
export type Box = Size & { x: number; y: number }
export type Side = 'left' | 'right' | 'top' | 'bottom'

const STEP = { width: 124, height: 54 }
const MARKER = { width: 26, height: 26 }
const JOIN = { width: 22, height: 22 }

/** A node's size here, and about what it is in the editor, where its place was saved. */
function sizes({ kind }: RunPipelineNode): { here: Size; editor: Size } {
  if (isStep(kind)) return { here: STEP, editor: { width: 220, height: 118 } }
  if (kind === 'join') return { here: JOIN, editor: { width: 40, height: 40 } }
  return { here: MARKER, editor: { width: 196, height: 66 } }
}

/** Nodes whose middles are closer than this in the editor are side by side, not above each other. */
const SAME_ROW = 80
/** The least and the most the places are scaled by. */
const MIN_SCALE = 0.35
const MAX_SCALE = 1

const clampScale = (scale: number) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale))

/**
 * Where the nodes go: the editor's places, drawn together as far as the smaller nodes allow
 * without touching. The nodes of a row say how far across, those above each other how far down.
 * `turned`, it goes from the top down instead of from left to right, for a narrow page.
 */
export function layout(nodes: RunPipelineNode[], turned = false): Map<number, Box> {
  const placed = nodes.map((node) => {
    const { here, editor } = sizes(node)
    const [x, y] = [node.x + editor.width / 2, node.y + editor.height / 2]
    return { id: node.id, here, join: node.kind === 'join', x: turned ? y : x, y: turned ? x : y }
  })
  const pairs = placed.flatMap((a, i) => placed.slice(i + 1).map((b) => ({ a, b, dx: Math.abs(a.x - b.x), dy: Math.abs(a.y - b.y) })))

  let across = MIN_SCALE
  for (const { a, b, dx, dy } of pairs) {
    if (dy >= SAME_ROW || dx === 0) continue
    const gap = a.join || b.join ? 16 : 24
    across = Math.max(across, ((a.here.width + b.here.width) / 2 + gap) / dx)
  }
  across = clampScale(across)
  let down = MIN_SCALE
  for (const { a, b, dx, dy } of pairs) {
    if (dy === 0 || dx * across >= (a.here.width + b.here.width) / 2 + 8) continue
    down = Math.max(down, ((a.here.height + b.here.height) / 2 + 26) / dy)
  }
  down = clampScale(down)

  return new Map(
    placed.map(({ id, here, x, y }) => [
      id,
      { ...here, x: Math.round(x * across - here.width / 2), y: Math.round(y * down - here.height / 2) },
    ]),
  )
}

const turn = ({ x, y, width, height }: Box): Box => ({ x: y, y: x, width: height, height: width })
const TURNED = { left: 'top', right: 'bottom', top: 'left', bottom: 'right' } as const

/** The sides a link leaves and arrives at: across to a node on the right, straight to one above or
 * below, and round the outside back to one on the left, e.g. from a fixer to its check. */
export function sidesOf(from: Box, to: Box, turned = false): { from: Side; to: Side; back: boolean } {
  if (turned) {
    const sides = sidesOf(turn(from), turn(to))
    return { ...sides, from: TURNED[sides.from], to: TURNED[sides.to] }
  }
  if (to.x >= from.x + from.width) return { from: 'right', to: 'left', back: false }
  const above = to.y + to.height <= from.y
  const below = to.y >= from.y + from.height
  if (to.x + to.width <= from.x) {
    if (above) return { from: 'left', to: 'bottom', back: true }
    if (below) return { from: 'left', to: 'top', back: true }
    return { from: 'bottom', to: 'bottom', back: true }
  }
  return above ? { from: 'top', to: 'bottom', back: false } : { from: 'bottom', to: 'top', back: false }
}

/** How wide and high the nodes are together. */
export function extentOf(boxes: Iterable<Box>): Size {
  const all = [...boxes]
  if (!all.length) return { width: 0, height: 0 }
  const span = (starts: number[], ends: number[]) => Math.max(...ends) - Math.min(...starts)
  return {
    width: span(all.map((box) => box.x), all.map((box) => box.x + box.width)),
    height: span(all.map((box) => box.y), all.map((box) => box.y + box.height)),
  }
}

/** What the marks' captions and the controls take around the nodes. */
const AROUND = { width: 68, height: 66 }
/** Smaller than this, the steps are hard to read. */
const READABLE = 0.7

export type Layout = {
  boxes: Map<number, Box>
  turned: boolean
  /** With what's around the nodes. */
  extent: Size
}

/** The nodes' places for a box this wide: from left to right, or from the top down when that way
 * they'd be too small to read, and larger so. */
export function layoutFor(nodes: RunPipelineNode[], width: number): Layout {
  const lay = (turned: boolean): Layout => {
    const boxes = layout(nodes, turned)
    const extent = extentOf(boxes.values())
    return { boxes, turned, extent: { width: extent.width + AROUND.width, height: extent.height + AROUND.height } }
  }
  const flat = lay(false)
  if (width / flat.extent.width >= READABLE) return flat
  const turned = lay(true)
  return turned.extent.width < flat.extent.width ? turned : flat
}

/** Room for the captions of the marks, which stick out of them, and for the controls below. */
export const PADDING = { x: 34, top: 20, bottom: 46 }
/** A pipeline that only fits smaller than this starts at a readable size instead, partly in view. */
const LEAST_FIT = 0.5

/** Where one axis starts, for `size` in `room`: in the middle, or as near to having `focus` there as
 * leaves no gap at an end. */
const startOf = (size: number, room: number, focus: number) =>
  size <= room ? (room - size) / 2 : Math.min(0, Math.max(room - size, room / 2 - focus))

/** The view a pipeline too long to fit its box starts with, around `focus` or else its beginning.
 * Null when it fits. */
export function longView({ boxes }: Layout, box: Size, focus?: Box): { x: number; y: number; zoom: number } | null {
  const { width, height } = extentOf(boxes.values())
  const room = { width: box.width - 2 * PADDING.x, height: box.height - PADDING.top - PADDING.bottom }
  if (Math.min(room.width / width, room.height / height) >= LEAST_FIT) return null
  const zoom = READABLE
  const left = Math.min(...[...boxes.values()].map(({ x }) => x))
  const top = Math.min(...[...boxes.values()].map(({ y }) => y))
  const middle = focus ? { x: focus.x + focus.width / 2 - left, y: focus.y + focus.height / 2 - top } : { x: 0, y: 0 }
  return {
    x: PADDING.x + startOf(width * zoom, room.width, middle.x * zoom) - left * zoom,
    y: PADDING.top + startOf(height * zoom, room.height, middle.y * zoom) - top * zoom,
    zoom,
  }
}

/** The nodes as they're read, along the way the pipeline goes. */
export const inReadingOrder = <T extends { id: number }>(nodes: T[], boxes: Map<number, Box>, turned = false): T[] =>
  nodes.toSorted((a, b) => {
    const [one, other] = [boxes.get(a.id)!, boxes.get(b.id)!]
    return turned ? one.y - other.y || one.x - other.x : one.x - other.x || one.y - other.y
  })
