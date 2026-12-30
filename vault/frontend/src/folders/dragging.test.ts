import { expect, it } from 'vitest'
import { canDropInto, draggedWith } from './dragging'
import { entry, folder } from './samples'
import { buildTree } from './tree'

const inWork = entry('mail', 1)
const loose = entry('router')
const other = entry('github')
const { byId } = buildTree([folder(1, 'Work'), folder(2, 'Staging', 1), folder(3, 'Home')], [inWork, loose, other])
const targets = [null, ...byId.values()]

it('takes all the selected secrets along with one of them', () => {
  expect(draggedWith(loose, [inWork, loose])).toEqual({ kind: 'secrets', secrets: [inWork, loose] })
})

it('takes a secret that is not selected alone', () => {
  expect(draggedWith(other, [inWork, loose])).toEqual({ kind: 'secrets', secrets: [other] })
})

it('drops secrets anywhere but where they all are', () => {
  const allowedFor = (secrets: (typeof loose)[]) =>
    targets.filter((target) => canDropInto({ kind: 'secrets', secrets }, target)).map((target) => target?.name ?? null)
  expect(allowedFor([loose])).toEqual(['Work', 'Staging', 'Home'])
  expect(allowedFor([inWork])).toEqual([null, 'Staging', 'Home'])
  expect(allowedFor([inWork, loose])).toEqual([null, 'Work', 'Staging', 'Home'])
})

it('drops a folder where its Move allows it', () => {
  const allowed = targets.filter((target) => canDropInto({ kind: 'folder', folder: byId.get(1)! }, target))
  expect(allowed.map((target) => target?.name ?? null)).toEqual(['Home'])
})

it('drops nothing when nothing is dragged', () => {
  expect(targets.some((target) => canDropInto(null, target))).toBe(false)
})
