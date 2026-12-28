import { expect, it } from 'vitest'
import { stack } from './stack'

const cards = (...tops: number[]) => tops.map((top) => ({ top, height: 100 }))

it('puts threads at their texts, and moves those down that would overlap', () => {
  expect(stack([])).toEqual([])
  expect(stack(cards(10, 300))).toEqual([10, 300])
  expect(stack(cards(10, 20, 30, 500))).toEqual([10, 124, 238, 500])
  expect(stack(cards(-14))).toEqual([0])
})

it('keeps the active one at its text when there is room above', () => {
  expect(stack(cards(300, 310, 320), 1)).toEqual([196, 310, 424])
  expect(stack(cards(300, 310, 320), 2)).toEqual([92, 206, 320])
  expect(stack(cards(10, 20), 1)).toEqual([0, 114])
  expect(stack(cards(0, 500, 510), 2)).toEqual([0, 396, 510])
})
