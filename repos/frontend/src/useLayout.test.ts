import { describe, expect, it } from 'vitest'
import { FORMER, OURS } from './kept'
import { storage } from './storage.testing'
import { keepLayout, readLayout } from './useLayout'

const [now, former] = [`${OURS}layout`, `${FORMER}layout`]

describe('The chosen layout', () => {
  it('is taken over from the package’s former name, once', () => {
    const kept = storage()
    kept.setItem(former, 'split')
    expect(readLayout(kept)).toBe('split')
    expect(kept.all).toEqual(new Map([[now, 'split']]))
    keepLayout(kept, 'unified')
    kept.setItem(former, 'split')
    expect(readLayout(kept)).toBe('unified')
    expect(kept.all).toEqual(new Map([[now, 'unified']]))
  })

  it('stays where it is when it can’t be taken over', () => {
    const kept = storage()
    kept.setItem(former, 'split')
    kept.room = 0
    expect(readLayout(kept)).toBe('split')
    expect(kept.all).toEqual(new Map([[former, 'split']]))
    kept.setItem(former, 'other')
    expect(readLayout(kept)).toBe('unified')
    expect(kept.all).toEqual(new Map([[former, 'other']]))
  })

  it('is unified without a choice or a storage', () => {
    expect([readLayout(storage()), readLayout(null)]).toEqual(['unified', 'unified'])
    const off = storage()
    off.getItem = () => { throw new Error('off') }
    expect(readLayout(off)).toBe('unified')
  })
})
