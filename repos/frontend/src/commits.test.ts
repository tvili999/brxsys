import { describe, expect, it } from 'vitest'
import { readCommits, stepFrom, whatIsShown, writtenAt, type Commit } from './commits'
import { Nonsense } from './contract'
import { readHash, writeHash } from './pageHash'

const commit = (id: string): Commit => ({ id, author: 'Anna', created_at: '2026-05-04T08:15:00Z', message: id, added: null, removed: null })
const three = ['a', 'b', 'c'].map(commit)

describe('readCommits', () => {
  it('reads what’s there, and leaves out counts that aren’t known', () => {
    const answered = { id: 'a', author: 'Anna', created_at: '2026-05-04T08:15:00Z', message: 'a' }
    const { commits } = readCommits({ version: '1', commits: [answered, { ...answered, id: 'b', added: 2, removed: 0 }] })
    expect(commits.map(({ added, removed }) => [added, removed])).toEqual([[null, null], [2, 0]])
  })

  it('refuses what the contract doesn’t say', () => {
    for (const wrong of [null, {}, { version: '1' }, { version: '1', commits: [{}] }, { version: '1', commits: [{ ...commit('a'), id: '' }] }]) {
      expect(() => readCommits(wrong)).toThrow(Nonsense)
    }
  })
})

describe('whatIsShown', () => {
  it('numbers the commits from the oldest', () => {
    expect(whatIsShown('a', three, false)).toMatchObject({ kind: 'commit', number: 1 })
    expect(whatIsShown('c', three, false)).toMatchObject({ kind: 'commit', number: 3 })
  })

  it('goes back to all the changes when the commit is gone', () => {
    expect(whatIsShown('gone', three, false)).toEqual({ kind: 'gone', id: 'gone' })
    expect(whatIsShown('gone', [], false)).toEqual({ kind: 'gone', id: 'gone' })
  })

  it('waits for the commits only while they can still come', () => {
    expect(whatIsShown('a', null, false)).toEqual({ kind: 'waiting' })
    expect(whatIsShown('a', null, true)).toEqual({ kind: 'all' })
    expect(whatIsShown(null, null, false)).toEqual({ kind: 'all' })
  })
})

describe('stepFrom', () => {
  const step = (picked: string | null, by: 1 | -1, commits: Commit[] | null = three) => stepFrom(whatIsShown(picked, commits, false), commits, by)

  it('goes from all the changes to the first commit, and on to the last one', () => {
    expect(step(null, 1)).toEqual({ to: 'a' })
    expect(step('a', 1)).toEqual({ to: 'b' })
    expect(step('c', 1)).toBe(null)
  })

  it('goes back to all the changes before the first commit', () => {
    expect(step('b', -1)).toEqual({ to: 'a' })
    expect(step('a', -1)).toEqual({ to: null })
    expect(step(null, -1)).toBe(null)
  })

  it('goes nowhere without commits', () => {
    for (const none of [[], null]) expect(step(null, 1, none)).toBe(null)
  })
})

it('says the year only when it isn’t this one', () => {
  const now = new Date('2026-12-29T12:00:00Z')
  expect(writtenAt('2026-05-04T08:15:00Z', now)).not.toContain('2026')
  expect(writtenAt('2024-05-04T08:15:00Z', now)).toContain('2024')
  expect(writtenAt('soon', now)).toBe(null)
})

describe('the page’s hash', () => {
  const address = 'https://git.example.com/a/b/-/merge_requests/1?x=1&commit=no#note_7'

  it('has the address and the commit', () => {
    for (const commit of ['5b0c2d1e', 'a&b=c#d', null]) {
      expect(readHash(`#${writeHash({ address, commit })}`)).toEqual({ address, commit })
    }
  })

  it('reads links from before there were commits, and those that aren’t encoded', () => {
    expect(readHash(`#${encodeURIComponent(address)}`)).toEqual({ address, commit: null })
    expect(readHash('#https://git.example.com/a?b=c')).toEqual({ address: 'https://git.example.com/a?b=c', commit: null })
    expect(readHash('#100%')).toEqual({ address: '100%', commit: null })
    expect(readHash('')).toEqual({ address: '', commit: null })
  })
})
