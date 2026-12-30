import { describe, expect, it } from 'vitest'
import { searchIn, stepThrough } from './graphSearch'
import type { Row } from './lanes'

const row = (id: string, author: string, message: string): Row => ({
  commit: { id, author, message, parents: [], created_at: '', added: null, removed: null, url: '' },
  refs: [],
  lane: 0,
  color: 'accent',
  above: [],
  below: [],
  joining: [],
  leaving: [],
})
const rows = [row('abcdef01', 'Anna', 'Fix the café\n\nBen asked'), row('12345678', 'Bén', 'Start'), row('abc99999', 'Anna', 'Add abcde')]
const found = (text: string) => searchIn(rows, text, null).matches

describe('searching the commits', () => {
  it('looks at titles, authors and hashes', () => {
    expect(found('CAFE')).toEqual(['abcdef01'])
    expect(found('ben')).toEqual(['12345678'])
    expect(found('abcde')).toEqual(['abcdef01', 'abc99999'])
    expect(found('2345')).toEqual([])
    expect(found('  ')).toEqual([])
  })

  it('steps through them, round and round', () => {
    const search = searchIn(rows, 'anna', null)
    expect(search.current).toBe('abcdef01')
    expect(stepThrough(search, 1).current).toBe('abc99999')
    expect(stepThrough(stepThrough(search, 1), 1).current).toBe('abcdef01')
    expect(stepThrough(search, -1).current).toBe('abc99999')
    const none = searchIn(rows, 'nobody', null)
    expect(stepThrough(none, 1)).toBe(none)
  })

  it('stays at its commit when more are loaded', () => {
    expect(searchIn(rows, 'anna', 'abc99999').current).toBe('abc99999')
    expect(searchIn(rows.slice(0, 2), 'anna', 'abc99999').current).toBe('abcdef01')
  })
})
