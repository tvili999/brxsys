import { expect, it } from 'vitest'
import { shiftOf } from './keptRows'

const tops = (...keys: string[]) => new Map(keys.map((key, at) => [key, at * 70]))

it('follows the rows that were in sight, and not one that moved by itself', () => {
  expect(shiftOf(tops('a', 'b', 'c'), tops('new', 'a', 'b', 'c'))).toBe(70)
  expect(shiftOf(tops('a', 'b', 'c', 'd'), tops('d', 'a', 'b', 'c'))).toBe(70)
  expect(shiftOf(tops('a', 'b', 'c'), tops('a', 'b', 'c', 'd'))).toBe(0)
  expect(shiftOf(tops('gone', 'b', 'c'), tops('b', 'c'))).toBe(-70)
})

it('stays when none of them is left', () => {
  expect(shiftOf(tops('a'), tops('b'))).toBe(0)
  expect(shiftOf(new Map(), tops('b'))).toBe(0)
})
