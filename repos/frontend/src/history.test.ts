import { describe, expect, it } from 'vitest'
import { branchNamed, pathOfHistory, readHistoryPage, readRefs, sameRefs } from './history'

const commit = { id: 'a', parents: ['b', 'b', 'c'], author: 'Anna', created_at: '2026-05-04T08:15:00Z', message: 'One', url: 'https://git.example.com/a' }
const refs = readRefs({
  default_branch: 'main',
  branches: [{ name: 'a', commit: '1' }, { name: 'main', commit: '2' }],
  tags: [{ name: 'main', commit: '3' }],
})

describe('the branches and tags', () => {
  it('have the default branch first', () => {
    expect(refs.all.map(({ kind, name }) => `${kind} ${name}`)).toEqual(['branch main', 'branch a', 'tag main'])
    expect(branchNamed(refs, 'main')?.commit).toBe('2')
    expect(branchNamed(refs, 'gone')).toBeNull()
  })

  it('can be none', () => {
    expect(readRefs({ branches: [], tags: [] })).toEqual({ defaultBranch: null, all: [] })
    expect(readRefs({ default_branch: 'gone', branches: [], tags: [] }).defaultBranch).toBeNull()
    expect(() => readRefs({ branches: [{ name: 'a' }], tags: [] })).toThrow()
  })

  it('are the same in another order, but not at another commit', () => {
    expect(sameRefs(refs, { ...refs, all: refs.all.toReversed() })).toBe(true)
    const moved = refs.all.map((ref) => (ref.kind === 'tag' ? { ...ref, commit: '4' } : ref))
    expect(sameRefs(refs, { ...refs, all: moved })).toBe(false)
    expect(sameRefs(refs, { ...refs, defaultBranch: 'a' })).toBe(false)
  })
})

describe('a page of commits', () => {
  it('has each parent once', () => {
    const page = readHistoryPage({ commits: [commit], next: '2' })
    expect(page.next).toBe('2')
    expect(page.commits[0]).toMatchObject({ id: 'a', parents: ['b', 'c'], added: null })
  })

  it('is refused when it isn’t what it should be', () => {
    for (const wrong of [{ parents: 'b' }, { parents: [1] }, { url: 'javascript:alert(1)' }, { id: '' }]) {
      expect(() => readHistoryPage({ commits: [{ ...commit, ...wrong }] })).toThrow()
    }
    expect(() => readHistoryPage({})).toThrow()
  })

  it('is asked for by the project’s address', () => {
    expect(pathOfHistory('https://git.example.com/a?b', null, null)).toBe('project/commits?url=https%3A%2F%2Fgit.example.com%2Fa%3Fb')
    expect(pathOfHistory('x', 'abc', '2-d')).toBe('project/commits?url=x&from=abc&page=2-d')
  })
})
