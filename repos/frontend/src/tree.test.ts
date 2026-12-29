import { describe, expect, it } from 'vitest'
import { buildTree, filterPaths, splitPath, treeOrder, type Node } from './tree'

const show = (nodes: Node[]): unknown[] =>
  nodes.map((node) => (node.kind === 'file' ? node.name : { [node.name]: show(node.children) }))

describe('buildTree', () => {
  it('has folders first, by name', () => {
    const paths = ['src/runner.rs', 'README.md', 'tests/a.mjs', 'src/api/runs.rs', 'src/board.rs', 'src/api/a10.rs', 'src/api/a9.rs']
    expect(show(buildTree(paths))).toEqual([
      { src: [{ api: ['a9.rs', 'a10.rs', 'runs.rs'] }, 'board.rs', 'runner.rs'] },
      { tests: ['a.mjs'] },
      'README.md',
    ])
  })

  it('makes one row of folders with a single folder in them', () => {
    expect(show(buildTree(['a/b/c/one', 'a/b/c/two']))).toEqual([{ 'a/b/c': ['one', 'two'] }])
    expect(show(buildTree(['a/b/c/one', 'a/b/two']))).toEqual([{ 'a/b': [{ c: ['one'] }, 'two'] }])
    expect(show(buildTree(['a/b/one', 'a/c/two']))).toEqual([{ a: [{ b: ['one'] }, { c: ['two'] }] }])
  })

  it('gives every folder its whole path', () => {
    const [folder] = buildTree(['a/b/c/one', 'a/b/two'])
    expect(folder).toMatchObject({ path: 'a/b', children: [{ path: 'a/b/c' }, { name: 'two' }] })
  })

  it('takes any names', () => {
    const paths = ['__proto__/constructor', 'a', 'a/b', 'é ű/<b>.md', 'a']
    const all = [{ ['__proto__']: ['constructor'] }, { a: ['b'] }, { 'é ű': ['<b>.md'] }, 'a', 'a']
    expect(show(buildTree(paths))).toEqual(all)
    expect(buildTree([])).toEqual([])
  })

  it('tells the order of its files', () => {
    expect(treeOrder(buildTree(['b', 'src/z', 'a', 'src/lib/x']))).toEqual([3, 1, 2, 0])
  })
})

it('filters by any part of the path', () => {
  const paths = ['docs/Árvíz.md', 'src/a.rs', 'src/docs.rs']
  expect(filterPaths(paths, ' DOCS ')).toEqual([true, false, true])
  expect(filterPaths(paths, 'arviz')).toEqual([true, false, false])
  expect(filterPaths(paths, '')).toEqual([true, true, true])
  expect(filterPaths(paths, '.*')).toEqual([false, false, false])
})

it('splits a path', () => {
  expect(splitPath('a/b/c.rs')).toEqual(['a/b/', 'c.rs'])
  expect(splitPath('c.rs')).toEqual(['', 'c.rs'])
})
