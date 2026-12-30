import { describe, expect, it } from 'vitest'
import { Nonsense } from './contract'
import { askAgainAfter, readMerging, reasonOf, type Why } from './merging'

const answer = {
  version: '1',
  state: 'open',
  me: 'Anna',
  may_merge: true,
  delete_branch: { on: true, fixed: false },
  squash: { on: false, fixed: true },
}
const blocked = (why: string, more: object = {}) => readMerging({ ...answer, blocked: { why }, ...more })

describe('readMerging', () => {
  it('reads what the contract says, with nothing for what is left out', () => {
    expect(readMerging(answer)).toEqual({ ...answer, blocked: null, pipeline: null, behind: null, merged: null, failed: null })
    const merged = { by: 'Ben', at: '2026-05-04T10:00:00Z' }
    expect(readMerging({ ...answer, state: 'merged', merged }).merged).toEqual(merged)
  })

  it('takes a reason that it doesn’t know for one', () => {
    expect(blocked('stars').blocked).toEqual({ why: 'other', said: null })
    expect(readMerging({ ...answer, blocked: {} }).blocked?.why).toBe('other')
  })

  it('doesn’t link to what isn’t a page', () => {
    const pipeline = { state: 'failed', url: 'javascript:alert(1)' }
    expect(blocked('pipeline_failed', { pipeline }).pipeline).toEqual({ state: 'failed', url: null })
  })

  it('refuses anything else', () => {
    for (const wrong of [null, {}, { ...answer, state: 'lost' }, { ...answer, squash: null }, { ...answer, blocked: 'no' }]) {
      expect(() => readMerging(wrong)).toThrow(Nonsense)
    }
  })
})

describe('reasonOf', () => {
  const says = (why: Why, more: object = {}) => reasonOf(blocked(why, more), 'main', 'Git')
  it('says each reason, and nothing without one', () => {
    expect(reasonOf(readMerging(answer), 'main', 'Git')).toBeNull()
    expect(says('behind', { behind: 113 })?.text).toBe('113 commits behind main')
    expect(says('behind', { behind: 1 })?.text).toBe('1 commit behind main')
    expect(says('behind')?.text).toBe('Behind main')
    expect(says('checking')?.text).toBe('Git is still checking')
    expect(says('conflicts')?.text).toBe('Conflicts with main')
    expect(says('draft')?.text).toBe('Still a draft')
    expect(says('other')?.text).toContain('Look in Git')
    expect(blocked('other', { blocked: { why: 'other', said: 'No approval.' } }).blocked?.said).toBe('No approval.')
  })

  it('leads to the pipeline', () => {
    const url = 'https://git.example.com/pipelines/7'
    expect(says('pipeline_failed', { pipeline: { state: 'failed', url } })).toMatchObject({ text: 'Pipeline failed', link: url })
  })
})

it('asks more often while something is going on', () => {
  expect(askAgainAfter(null, 30_000)).toBe(30_000)
  expect(askAgainAfter(blocked('draft'), 30_000)).toBe(30_000)
  expect(askAgainAfter(blocked('pipeline_running'), 30_000)).toBe(10_000)
  expect(askAgainAfter(blocked('checking'), 30_000)).toBe(3_000)
})
