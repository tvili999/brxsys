import { describe, expect, it } from 'vitest'
import { Drafts, type Draft } from './drafts'
import { storage } from './storage.testing'

const draft = (more: Partial<Draft> = {}): Draft => ({
  id: 'd1',
  kind: 'start',
  place: { version: '1', old_path: 'a', new_path: 'a', lines: { start: { side: 'old', line: 1 }, end: { side: 'new', line: 2 } } },
  discussion: null,
  comment: null,
  body: 'Text',
  sent: null,
  ...more,
})

describe('Drafts with a former name', () => {
  const sent = draft({ id: 'd2', kind: 'reply', place: null, discussion: '7', sent: { at: 5, before: ['3'] } })
  const before = () => {
    const kept = storage()
    const drafts = new Drafts(kept, 'old:1:')
    drafts.put(draft())
    drafts.put(sent)
    return kept
  }
  const open = (kept: ReturnType<typeof storage> | null) => new Drafts(kept, 'new:1:', 'old:1:')
  const names = (kept: ReturnType<typeof storage>) => [...kept.all.keys()].sort()

  it('are taken over once, as they were', () => {
    const kept = before()
    kept.setItem('old:2:d3', kept.getItem('old:1:d1')!)
    const drafts = open(kept)
    expect(drafts.list()).toEqual([draft(), sent])
    expect(names(kept)).toEqual(['new:1:d1', 'new:1:d2', 'old:2:d3'])
    expect(open(kept).list()).toEqual([draft(), sent])
    drafts.remove('d1')
    drafts.remove('d2')
    expect(open(kept).list()).toEqual([])
  })

  it('leave what isn’t a draft where it is', () => {
    const kept = storage()
    kept.setItem('old:1:d1', '{')
    expect(open(kept).list()).toEqual([])
    expect(kept.all).toEqual(new Map([['old:1:d1', '{']]))
  })

  it('aren’t there twice, and don’t replace what was written since', () => {
    const kept = before()
    const again = kept.getItem('old:1:d1')!
    const drafts = open(kept)
    kept.setItem('old:1:d1', again)
    expect(open(kept).list()).toHaveLength(2)
    expect(names(kept)).toEqual(['new:1:d1', 'new:1:d2'])
    drafts.put(draft({ body: 'Newer' }))
    kept.setItem('old:1:d1', again)
    expect(open(kept).get('d1')?.body).toBe('Newer')
    expect(kept.getItem('old:1:d1')).toBe(again)
  })

  it('stay in their old entries while the storage is full', () => {
    const kept = before()
    kept.room = 0
    const drafts = open(kept)
    expect(drafts.list()).toEqual([draft(), sent])
    expect(names(kept)).toEqual(['old:1:d1', 'old:1:d2'])
    // What fits in the old entry is kept there, also that it was sent.
    drafts.put(draft({ body: 'T' }))
    expect([drafts.keeps('d1'), open(kept).get('d1')?.body]).toEqual([true, 'T'])
    drafts.put(draft({ body: 'Longer than before' }))
    expect([drafts.keeps('d1'), open(kept).get('d1')?.body]).toEqual([false, 'T'])
    drafts.remove('d2')
    expect(names(kept)).toEqual(['old:1:d1'])
    kept.room = Infinity
    drafts.put(draft({ body: 'Longer than before' }))
    expect(names(kept)).toEqual(['new:1:d1'])
    expect([drafts.keeps('d1'), open(kept).get('d1')?.body]).toEqual([true, 'Longer than before'])
  })

  it('follow another tab while they’re in their old entries', () => {
    const kept = before()
    kept.room = 0
    const drafts = open(kept)
    // Sent by the tab that wrote it.
    drafts.changed('old:1:d2', null)
    expect(drafts.list()).toEqual([draft()])
    // Taken over by another one.
    drafts.changed('new:1:d1', JSON.stringify(draft({ body: 'There' })))
    drafts.changed('old:1:d1', null)
    expect(drafts.get('d1')?.body).toBe('There')
    // A new one is left to the tab that writes it.
    drafts.changed('old:1:d3', JSON.stringify(draft()))
    expect(drafts.list()).toHaveLength(1)
  })

  it('do without a storage that’s switched off', () => {
    expect(open(null).list()).toEqual([])
    const off = before()
    off.getItem = () => { throw new Error('off') }
    expect(open(off).list()).toEqual([])
    expect(names(off)).toEqual(['old:1:d1', 'old:1:d2'])
  })
})
