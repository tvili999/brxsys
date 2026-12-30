import { describe, expect, it } from 'vitest'
import { heightOf, rangeIn, rowAt, topOf, whatIsRead, type Places } from './graphPlaces'

const closed: Places = { count: 10, rowPx: 10, openedAt: -1, gap: 0 }
const opened: Places = { count: 10, rowPx: 10, openedAt: 2, gap: 100 }
const ids = [...'abcdefghij']
const every = () => true

describe('the places of the rows', () => {
  it('make room under the opened one', () => {
    expect([2, 3, 9].map((index) => topOf(closed, index))).toEqual([20, 30, 90])
    expect([2, 3, 9].map((index) => topOf(opened, index))).toEqual([20, 130, 190])
    expect([heightOf(closed), heightOf(opened)]).toEqual([100, 200])
    expect(heightOf({ ...opened, openedAt: 9 })).toBe(200)
  })

  it('are found again from where something is', () => {
    expect([-5, 0, 29, 30, 500].map((y) => rowAt(closed, y))).toEqual([0, 0, 2, 3, 9])
    expect([29, 30, 129, 130, 199].map((y) => rowAt(opened, y))).toEqual([2, 2, 2, 3, 9])
    expect(rangeIn(opened, 15, 135)).toEqual({ from: 1, to: 4 })
    expect(rangeIn({ ...closed, count: 0 }, 0, 100)).toEqual({ from: 0, to: 0 })
  })
})

describe('what’s being read', () => {
  it('is the opened commit while any of it is in sight', () => {
    expect(whatIsRead({ ids, places: opened, listTop: 50 }, 100, every)).toBe('c')
    expect(whatIsRead({ ids, places: opened, listTop: -125 }, 100, every)).toBe('c')
    expect(whatIsRead({ ids, places: opened, listTop: -135 }, 100, every)).toBe('d')
  })

  it('is else the first row in sight that’s still there', () => {
    expect(whatIsRead({ ids, places: closed, listTop: -25 }, 30, every)).toBe('c')
    expect(whatIsRead({ ids, places: closed, listTop: -25 }, 30, (id) => id > 'd')).toBe('e')
    expect(whatIsRead({ ids, places: closed, listTop: -25 }, 30, () => false)).toBeNull()
  })

  it('is nothing at the top, where new commits should be seen', () => {
    expect(whatIsRead({ ids, places: closed, listTop: 5 }, 100, every)).toBeNull()
  })
})
