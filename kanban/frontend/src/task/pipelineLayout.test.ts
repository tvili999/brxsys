import { describe, expect, it } from 'vitest'
import type { NodeKind, RunPipelineNode } from '../api'
import { extentOf, inReadingOrder, layout, layoutFor, sidesOf, type Box } from './pipelineLayout'

const node = (id: number, kind: NodeKind, x: number, y: number): RunPipelineNode => ({ id, kind, name: '', x, y, config: {}, target_column_id: null })

/** Two checks, each with a fixer going back to the join before the first. */
const TWO_CHECKS = [
  node(1, 'start', -140, 0),
  node(2, 'agent', 80, 0),
  node(3, 'join', 440, 24),
  node(4, 'agent', 576, -24),
  node(5, 'agent', 860, 0),
  node(6, 'move', 1080, 0),
  node(7, 'agent', 592, -296),
  node(8, 'agent', 760, 272),
]

const touching = (a: Box, b: Box) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
const overlaps = (boxes: Map<number, Box>) => {
  const all = [...boxes.values()]
  return all.some((a, i) => all.slice(i + 1).some((b) => touching(a, b)))
}

describe('the places of the nodes', () => {
  it('are drawn together without nodes touching', () => {
    const boxes = layout(TWO_CHECKS)
    expect(overlaps(boxes)).toBe(false)
    expect(boxes.get(4)).toMatchObject({ width: 124, height: 54 })
    // It fits the page's main column with hardly any shrinking.
    expect(extentOf(boxes.values()).width).toBeLessThan(700)
  })

  it('stay apart for nodes put close to each other', () => {
    expect(overlaps(layout([node(1, 'agent', 0, 0), node(2, 'agent', 230, 0), node(3, 'agent', 0, 130)]))).toBe(false)
  })

  it('go from the top down when turned', () => {
    const boxes = layout(TWO_CHECKS, true)
    expect(overlaps(boxes)).toBe(false)
    expect(extentOf(boxes.values()).width).toBeLessThan(480)
    expect(inReadingOrder(TWO_CHECKS, boxes, true)[0].id).toBe(1)
    expect(boxes.get(5)!.y).toBeGreaterThan(boxes.get(4)!.y)
  })
})

it('turns a pipeline that would be too small to read otherwise', () => {
  expect(layoutFor(TWO_CHECKS, 800).turned).toBe(false)
  expect(layoutFor(TWO_CHECKS, 560).turned).toBe(false)
  expect(layoutFor(TWO_CHECKS, 340).turned).toBe(true)
  expect(layoutFor(TWO_CHECKS.slice(0, 2), 340).turned).toBe(false)
})

it('reads the nodes from left to right', () => {
  expect(inReadingOrder(TWO_CHECKS, layout(TWO_CHECKS)).map(({ id }) => id)).toEqual([1, 2, 3, 4, 7, 8, 5, 6])
})

describe('the sides a link goes between', () => {
  const at = (x: number, y: number): Box => ({ x, y, width: 100, height: 50 })
  const from = at(200, 200)

  it('are across to the right, and straight above or below', () => {
    expect(sidesOf(from, at(400, 0))).toEqual({ from: 'right', to: 'left', back: false })
    expect(sidesOf(from, at(220, 0))).toEqual({ from: 'top', to: 'bottom', back: false })
    expect(sidesOf(from, at(180, 400))).toEqual({ from: 'bottom', to: 'top', back: false })
  })

  it('are round the outside going back', () => {
    expect(sidesOf(from, at(0, 0))).toEqual({ from: 'left', to: 'bottom', back: true })
    expect(sidesOf(from, at(0, 400))).toEqual({ from: 'left', to: 'top', back: true })
    expect(sidesOf(from, at(0, 200))).toEqual({ from: 'bottom', to: 'bottom', back: true })
  })

  it('turn with the pipeline', () => {
    expect(sidesOf(from, at(200, 400), true)).toEqual({ from: 'bottom', to: 'top', back: false })
    expect(sidesOf(from, at(400, 0), true)).toEqual({ from: 'top', to: 'left', back: true })
  })
})
