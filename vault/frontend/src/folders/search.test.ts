import { describe, expect, it } from 'vitest'
import { entry, folder, show } from './samples'
import { searchTree } from './search'
import { buildTree } from './tree'

const FOLDERS = [folder(1, 'Work'), folder(2, 'Staging', 1), folder(3, 'Ügyek', 2), folder(4, 'Home'), folder(5, 'Empty', 1)]
const ENTRIES = [
  entry('github-login', 3, {
    description: 'The Build bot',
    fields: [{ id: 'a', name: 'api-token', kind: 'text', value: 'visible-value' }],
  }),
  entry('router', 4),
  entry('mail', 1),
  entry('loose', null),
]
const tree = buildTree(FOLDERS, ENTRIES)
const search = (query: string) => searchTree({ folders: FOLDERS, entries: ENTRIES, tree }, query)
const GITHUB_ONLY = [{ Work: [{ Staging: [{ Ügyek: ['github-login'] }] }] }]

describe('searchTree', () => {
  it('finds a secret by a part of its name, description, field names or folder path, whatever the case', () => {
    for (const query of ['HUB-lo', 'build BOT', 'Api-Tok', 'üGY', 'u\u0308gy', 'work/stag', '  github  ']) {
      expect(show(search(query)), query).toEqual(GITHUB_ONLY)
    }
  })

  it('finds a secret by its own name and its folder together', () => {
    expect(show(search('staging hub'))).toEqual(GITHUB_ONLY)
    expect(show(search('home hub'))).toEqual([])
  })

  it('never searches values', () => {
    expect(show(search('visible-value'))).toEqual([])
  })

  it('keeps only the folders on the way to a match, counting what was found', () => {
    const found = search('o')
    expect(show(found)).toEqual([
      { Home: ['router'] },
      { Work: [{ Staging: [{ Ügyek: ['github-login'] }] }, 'mail'] },
      'loose',
    ])
    expect(show(search('work'))).toEqual([{ Work: [{ Staging: [{ Ügyek: ['github-login'] }] }, 'mail'] }])
    expect(search('mail').byId.get(1)?.secretCount).toBe(1)
  })

  it('leaves the tree as it is without a query', () => {
    expect(search('')).toBe(tree)
    expect(search('  ')).toBe(tree)
  })
})
