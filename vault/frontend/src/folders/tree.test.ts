import { describe, expect, it } from 'vitest'
import type { Entry, Folder } from '../api'
import { buildTree, canMoveInto, folderChoices, withAncestors, type FolderNode, type Tree } from './tree'

const folder = (id: number, name: string, parent_id: number | null = null): Folder => ({ id, name, parent_id })
const entry = (name: string, folder_id: number | null = null): Entry => ({
  id: name,
  name,
  shared: true,
  overridden: false,
  folder_id,
  description: '',
  fields: [],
  created_at: '',
  updated_at: '',
})
const show = ({ folders, entries }: Tree | FolderNode): unknown[] => [
  ...folders.map((node) => ({ [node.name]: show(node) })),
  ...entries.map(({ name }) => name),
]

const FOLDERS = [folder(1, 'work'), folder(2, 'Staging', 1), folder(3, 'Home'), folder(4, 'Old', 2)]

describe('buildTree', () => {
  it('has folders first, by name, and the secrets in the order they came', () => {
    const tree = buildTree(
      [...FOLDERS, folder(5, 'Server 10', 1), folder(6, 'Server 9', 1)],
      [entry('b', 1), entry('loose'), entry('a', 4)],
    )
    expect(show(tree)).toEqual([
      { Home: [] },
      { work: [{ 'Server 9': [] }, { 'Server 10': [] }, { Staging: [{ Old: ['a'] }] }, 'b'] },
      'loose',
    ])
  })

  it('counts the secrets in the subfolders too', () => {
    const { byId } = buildTree(FOLDERS, [entry('a', 4), entry('b', 2), entry('c', 1), entry('d')])
    expect([1, 2, 3, 4].map((id) => byId.get(id)?.secretCount)).toEqual([3, 2, 0, 1])
  })

  it('gives every folder its path', () => {
    expect(buildTree(FOLDERS, []).byId.get(4)?.path).toBe('work/Staging/Old')
  })

  it('shows at the top what is in a folder it does not know', () => {
    expect(show(buildTree([folder(7, 'Lost', 99)], [entry('a', 98)]))).toEqual([{ Lost: [] }, 'a'])
  })
})

it('lists the folders to choose from in the order of the tree', () => {
  const choices = folderChoices(buildTree(FOLDERS, []))
  expect(choices.map(({ folder, depth }) => [folder.name, depth])).toEqual([
    ['Home', 0],
    ['work', 0],
    ['Staging', 1],
    ['Old', 2],
  ])
})

it('tells the folders around one', () => {
  const { byId } = buildTree(FOLDERS, [])
  expect(withAncestors(byId.get(4)!).map(({ name }) => name)).toEqual(['Old', 'Staging', 'work'])
  expect(withAncestors(null)).toEqual([])
})

it('moves a folder anywhere but where it is, into itself and into what is inside it', () => {
  const { byId } = buildTree(FOLDERS, [])
  const staging = byId.get(2)!
  const allowed = [null, ...byId.values()].filter((target) => canMoveInto(staging, target))
  expect(allowed.map((target) => target?.name ?? null)).toEqual([null, 'Home'])
})
