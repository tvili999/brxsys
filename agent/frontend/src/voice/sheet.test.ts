import { expect, it } from 'vitest'
import { limitsIn, restingAt, step } from './sheet'

it('rests at the height that’s nearest to where it’s let go', () => {
  expect(restingAt('half', 430, 0, 780)).toBe('half')
  expect(restingAt('half', 600, 0, 780)).toBe('full')
  expect(restingAt('full', 200, 0, 780)).toBe('bar')
  // A small phone's half is taller than half of it.
  expect([restingAt('half', 440, 0, 570), restingAt('bar', 230, 0, 570)]).toEqual(['full', 'half'])
})

it('goes on the way it’s flicked', () => {
  expect(restingAt('half', 450, 1, 780)).toBe('full')
  expect(restingAt('half', 400, -1, 780)).toBe('bar')
})

it('goes on to the next height once it’s dragged far enough, unless it’s flicked back', () => {
  expect(restingAt('bar', 150, 0, 780)).toBe('half')
  expect(restingAt('bar', 100, 0, 780)).toBe('bar')
  expect(restingAt('half', 340, 0, 780)).toBe('bar')
  expect(restingAt('bar', 150, -0.1, 780)).toBe('bar')
})

it('goes up and down in steps, and stays within the page', () => {
  expect([step('bar', 1), step('half', 1), step('full', 1), step('bar', -1)]).toEqual(['half', 'full', 'full', 'bar'])
  expect(limitsIn(780)).toEqual({ min: 76, max: 700 })
  expect(limitsIn(100)).toEqual({ min: 76, max: 76 })
})
