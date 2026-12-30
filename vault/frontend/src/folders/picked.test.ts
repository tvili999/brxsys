import { expect, it } from 'vitest'
import { chosenFolder, folderToSave } from './picked'
import { buildTree } from './tree'

const tree = buildTree([{ id: 1, parent_id: null, name: 'Work' }], [])

it('saves the folder only when another one was picked', () => {
  expect(folderToSave('untouched', tree)).toBeUndefined()
  expect(folderToSave(1, tree)).toBe(1)
  expect(folderToSave(null, tree)).toBeNull()
})

it('goes back to where the secret is when the picked folder was deleted meanwhile', () => {
  expect(chosenFolder(9, tree, 1)).toBe(1)
  expect(folderToSave(9, tree)).toBeUndefined()
  expect(chosenFolder(null, tree, 1)).toBeNull()
  expect(chosenFolder('untouched', tree, 1)).toBe(1)
})
