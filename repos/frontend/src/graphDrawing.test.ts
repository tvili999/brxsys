import { describe, expect, it } from 'vitest'
import { drawRows, widthOf } from './graphDrawing'
import type { Ref } from './history'
import { History } from './lanes'

const sizes = { rowPx: 20, lanePx: 10, sidePx: 5 }

function rowsOf(main: string, tips: string[], ...lines: string[]) {
  const refs = tips.map((commit): Ref => ({ kind: 'branch', name: commit, commit }))
  const history = new History(refs, { main, tips: refs })
  history.add(
    lines.map((line) => {
      const [id, ...parents] = line.split(' ')
      return { id, parents, author: '', created_at: '', message: '', added: null, removed: null, url: '' }
    }),
  )
  return history.rows
}

const pathsOf = (rows: ReturnType<typeof rowsOf>, openedAt = -1, gap = 0) => drawRows(rows, sizes, openedAt, gap).paths.map(({ path }) => path)

describe('drawing the lanes', () => {
  it('draws a line in one piece, from its first dot to its last', () => {
    const rows = rowsOf('c', ['c'], 'c b', 'b a', 'a')
    expect(pathsOf(rows)).toEqual(['M5 10V50'])
    expect(drawRows(rows, sizes, -1, 0).dots.map(({ x, y }) => [x, y])).toEqual([
      [5, 10],
      [5, 30],
      [5, 50],
    ])
  })

  it('goes on beside an opened commit, and below the last row when there’s more', () => {
    expect(pathsOf(rowsOf('c', ['c'], 'c b', 'b a'), 0, 100)).toEqual(['M5 10V140'])
    expect(pathsOf(rowsOf('a', ['a'], 'a'), 0, 100)).toEqual([])
  })

  it('curves out of a merge, and into the commit a branch started from', () => {
    const rows = rowsOf('m', ['m'], 'm a b', 'b a', 'a')
    expect(pathsOf(rows)).toEqual(['M5 10C5 15 15 15 15 20M15 40C15 45 5 45 5 50M15 20V40', 'M5 10V50'])
    expect(drawRows(rows, sizes, -1, 0).dots.map(({ isMerge }) => isMerge)).toEqual([true, false, false])
  })

  it('is as wide as its lanes', () => {
    expect([0, 1, 3].map((lanes) => widthOf(sizes, lanes))).toEqual([10, 10, 30])
  })
})
