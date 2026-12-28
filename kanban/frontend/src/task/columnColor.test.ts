import { expect, it } from 'vitest'
import { columnColor } from './columnColor'

it('is grey for the first column and blue for the ones after it', () => {
  expect(columnColor({ done: false, position: 0 })).toBe('var(--status-idle)')
  expect(columnColor({ done: false, position: 1 })).toBe('var(--bx-blue)')
  expect(columnColor({ done: false, position: 5 })).toBe('var(--bx-blue)')
})

it('is green for a done column, wherever it is', () => {
  expect(columnColor({ done: true, position: 0 })).toBe('var(--bx-green)')
  expect(columnColor({ done: true, position: 3 })).toBe('var(--bx-green)')
})
