import { describe, expect, it } from 'vitest'
import type { VersionSummary } from '../api'
import { hasOlder, pickedOf, shortDate, withNewest } from './list'

const list = (...numbers: number[]) => numbers.map((version) => ({ version, kind: version === 1 ? 'create' : 'edit' }) as VersionSummary)
const numbers = (versions: VersionSummary[]) => versions.map(({ version }) => version)

describe('the list of changes', () => {
  it('takes in new ones and keeps the older parts', () => {
    expect(numbers(withNewest([], list(3, 2, 1)))).toEqual([3, 2, 1])
    expect(numbers(withNewest(list(5, 4, 3, 2, 1), list(6, 5, 4)))).toEqual([6, 5, 4, 3, 2, 1])
    // The last one was saved again, and has another number.
    expect(numbers(withNewest(list(5, 4, 3, 2), list(7, 4, 3)))).toEqual([7, 4, 3, 2])
    // A gap: the older ones are loaded again when asked for.
    expect(numbers(withNewest(list(5, 4, 3), list(99, 98, 97)))).toEqual([99, 98, 97])
  })

  it('goes back to the creation', () => {
    expect(hasOlder(list(3, 2))).toBe(true)
    expect(hasOlder(list(3, 2, 1))).toBe(false)
    expect(hasOlder([])).toBe(false)
  })

  it('keeps the picked one, also when it was saved again', () => {
    expect(pickedOf(list(5, 3, 1), 3)?.version).toBe(3)
    expect(pickedOf(list(7, 3, 1), 5)?.version).toBe(7)
    expect(pickedOf(list(7, 3, 1), null)?.version).toBe(7)
    // Just made, and not in the list yet.
    expect(pickedOf(list(7, 3, 1), 8)?.version).toBe(7)
    expect(pickedOf([], 3)).toBeUndefined()
  })
})

it('dates are as short as they can be', () => {
  const now = new Date(2026, 2, 1, 0, 30)
  const at = (...date: [number, number, number, number]) => shortDate(new Date(...date).toISOString(), now)
  expect(at(2026, 2, 1, 0)).toMatch(/\d\d:00/)
  expect(at(2026, 1, 28, 0)).toBe('Yesterday')
  expect(at(2026, 1, 27, 23)).toMatch(/27/)
  expect(at(2026, 1, 27, 23)).not.toMatch(/2026/)
  expect(at(2025, 1, 27, 23)).toMatch(/2025/)
})
