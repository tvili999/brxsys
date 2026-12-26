import { describe, expect, it } from 'vitest'
import type { TreePage } from './api'
import { dropPlace, indent, Tree, zoneAt } from './tree'

/** `a(b c(d)) e`, as the backend lists it: ids 1 to 5. */
const page = (id: number, parent_id: number | null, position: number, depth: number): TreePage => ({
  id,
  parent_id,
  position,
  depth,
  title: 'abcde'[id - 1],
  version: 1,
  updated_at: '',
})
const [a, b, c, d, e] = [1, 2, 3, 4, 5]
const tree = new Tree([page(a, null, 0, 0), page(b, a, 0, 1), page(c, a, 1, 1), page(d, c, 0, 2), page(e, null, 1, 0)])

describe('Tree', () => {
  it('knows what is above and under a page', () => {
    expect(tree.path(d).map((p) => p.title)).toEqual(['a', 'c'])
    expect(tree.path(a)).toEqual([])
    expect(tree.path(99)).toEqual([])
    expect(tree.countUnder(a)).toBe(3)
    expect(tree.isWithin(d, a)).toBe(true)
    expect(tree.isWithin(a, a)).toBe(true)
    expect(tree.isWithin(a, d)).toBe(false)
    expect(tree.isWithin(null, a)).toBe(false)
  })
})

describe('dropPlace', () => {
  it('goes into a page, last', () => {
    expect(dropPlace(tree, e, a, 'inside', true)).toEqual({ parent: a, index: 2 })
    // Again into its own parent: the index doesn't count it.
    expect(dropPlace(tree, b, a, 'inside', true)).toEqual({ parent: a, index: 1 })
  })

  it('goes next to a page', () => {
    expect(dropPlace(tree, e, c, 'before', true)).toEqual({ parent: a, index: 1 })
    expect(dropPlace(tree, e, b, 'after', false)).toEqual({ parent: a, index: 1 })
    expect(dropPlace(tree, b, c, 'after', false)).toEqual({ parent: a, index: 1 })
    expect(dropPlace(tree, a, e, 'after', false)).toEqual({ parent: null, index: 1 })
  })

  it('goes before the first subpage below a page that shows them', () => {
    expect(dropPlace(tree, e, a, 'after', true)).toEqual({ parent: a, index: 0 })
    expect(dropPlace(tree, e, a, 'after', false)).toEqual({ parent: null, index: 1 })
    // The dragged page is its only one.
    expect(dropPlace(tree, d, c, 'after', true)).toEqual({ parent: a, index: 2 })
  })

  it('never goes into itself or its own subpages', () => {
    for (const over of [a, b, c, d]) {
      for (const zone of ['before', 'inside', 'after'] as const) expect(dropPlace(tree, a, over, zone, true)).toBeNull()
    }
  })
})

it('splits a row in its edges and its middle', () => {
  expect([2, 18, 34].map((y) => zoneAt(y, 36))).toEqual(['before', 'inside', 'after'])
})

it('leaves room for the names however deep they are', () => {
  const depths = Array.from({ length: 60 }, (_, depth) => indent(depth))
  expect(depths.slice(0, 4)).toEqual([0, 16, 32, 48])
  for (let depth = 1; depth < 20; depth++) expect(depths[depth]).toBeGreaterThan(depths[depth - 1])
  expect(Math.max(...depths)).toBeLessThanOrEqual(130)
})
