import { expect, it } from 'vitest'
import { OPEN_FOLDERS_KEY, readOpenFolders, rememberOpenFolders } from './openFolders'

const storageWith = (stored?: string) => {
  const items = new Map(stored === undefined ? [] : [[OPEN_FOLDERS_KEY, stored]])
  return {
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => void items.set(key, value),
  }
}

it('remembers which folders are open', () => {
  const storage = storageWith()
  rememberOpenFolders(() => storage, new Set([3, 7]))
  expect(readOpenFolders(() => storage)).toEqual(new Set([3, 7]))
})

it('starts with every folder closed when nothing usable is stored', () => {
  for (const stored of [undefined, 'not json', 'null', '{"a":1}', '["x",null]']) {
    expect(readOpenFolders(() => storageWith(stored))).toEqual(new Set())
  }
})

it('works without the browser keeping anything', () => {
  const refused = () => {
    throw new Error('storage is turned off')
  }
  expect(readOpenFolders(refused)).toEqual(new Set())
  expect(() => rememberOpenFolders(refused, new Set([1]))).not.toThrow()
})
