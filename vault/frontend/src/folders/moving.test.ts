import { expect, it } from 'vitest'
import { isOutside, movedTo, placeIn, placeOf } from './moving'
import { entry, folder } from './samples'
import { buildTree } from './tree'

const { byId } = buildTree([folder(1, 'Work'), folder(2, 'Staging', 1)], [])
const work = byId.get(1)!
const staging = byId.get(2)!

it('moves secrets only where at least one of them is not yet', () => {
  const inWork = entry('a', 1)
  const loose = entry('b')
  expect(isOutside([inWork], work)).toBe(false)
  expect(isOutside([loose], null)).toBe(false)
  expect(isOutside([inWork, loose], work)).toBe(true)
  expect(isOutside([inWork, loose], null)).toBe(true)
  expect(isOutside([], work)).toBe(false)
})

it('says where they went, also when the folder is new', () => {
  expect(movedTo('1 secret', placeOf(null))).toBe('1 secret moved to the top level')
  expect(movedTo('2 secrets', placeOf(staging))).toBe('2 secrets moved to Work/Staging')
  expect(movedTo('2 secrets', placeIn(staging, folder(3, 'New', 2)))).toBe('2 secrets moved to Work/Staging/New')
  expect(movedTo('2 secrets', placeIn(null, folder(3, 'New')))).toBe('2 secrets moved to New')
})
