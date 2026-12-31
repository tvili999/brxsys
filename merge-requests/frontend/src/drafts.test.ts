import { describe, expect, it } from 'vitest'
import { Drafts, type Draft, type Kept } from './drafts'

function storage(): Kept & { all: Map<string, string> } {
  const all = new Map<string, string>()
  return {
    all,
    get length() {
      return all.size
    },
    key: (at) => [...all.keys()][at] ?? null,
    getItem: (name) => all.get(name) ?? null,
    setItem: (name, value) => void all.set(name, value),
    removeItem: (name) => void all.delete(name),
  }
}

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

describe('Drafts', () => {
  it('are there again on the next page, but only for the same merge request', () => {
    const kept = storage()
    const drafts = new Drafts(kept, 'draft:1:')
    const all = [draft(), draft({ id: 'd2', kind: 'reply', place: null, discussion: '7', sent: { at: 5, before: ['3'] }, tried: [{ at: 4, before: [], body: 'Old' }] })]
    all.forEach((it) => drafts.put(it))
    expect(new Drafts(kept, 'draft:1:').list()).toEqual(all)
    expect(new Drafts(kept, 'draft:2:').list()).toEqual([])
    drafts.remove('d1')
    drafts.put(draft({ id: 'd2', body: ' ' }))
    expect(kept.all.size).toBe(0)
    expect(drafts.get('d2')?.body).toBe(' ')
  })

  it('keep a comment’s new text only once it’s another one', () => {
    const kept = storage()
    const drafts = new Drafts(kept, '')
    const edit = draft({ kind: 'edit', discussion: '7', comment: '8', was: 'Text' })
    drafts.put(edit)
    expect([drafts.list().length, kept.all.size]).toEqual([1, 0])
    drafts.put({ ...edit, body: 'Texts' })
    expect(new Drafts(kept, '').list()).toEqual([{ ...edit, body: 'Texts' }])
    drafts.put(edit)
    expect(kept.all.size).toBe(0)
  })

  it('follow another tab', () => {
    const kept = storage()
    const [here, there] = [new Drafts(kept, 'draft:'), new Drafts(kept, 'draft:')]
    here.put(draft())
    there.changed('draft:d1', kept.getItem('draft:d1'))
    expect(there.get('d1')).toEqual(draft())
    there.changed('other', 'x')
    there.changed('draft:d1', null)
    expect(there.list()).toEqual([])
  })

  it('work without storage, and leave out what isn’t a draft', () => {
    const full: Kept = { ...storage(), setItem: () => { throw new Error('full') } }
    const drafts = new Drafts(full, 'draft:')
    drafts.put(draft())
    expect(drafts.list()).toHaveLength(1)
    expect([drafts.keeps('d1'), new Drafts(storage(), '').keeps('d1')]).toEqual([false, true])
    full.setItem = () => {}
    drafts.put(draft({ body: 'Shorter' }))
    expect(drafts.keeps('d1')).toBe(true)
    const none = new Drafts(null, '')
    none.put(draft())
    expect(none.keeps('d1')).toBe(false)
    const kept = storage()
    for (const [at, json] of ['{', 'null', '{"kind":"start"}', '{"kind":"other","body":"x"}'].entries()) kept.setItem(`draft:${at}`, json)
    expect(new Drafts(kept, 'draft:').list()).toEqual([])
  })
})
