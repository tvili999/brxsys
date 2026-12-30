import { describe, expect, it } from 'vitest'
import { PREVIEW_GROUPS, previewStateOf, stepFrom } from './previewStates'

const ids = PREVIEW_GROUPS.flatMap(({ states }) => states.map(({ id }) => id))

describe('the states of the login preview', () => {
  it('opens the state in the address, and the first one for an unknown state', () => {
    expect(previewStateOf('?state=cancelled').id).toBe('cancelled')
    expect(previewStateOf('?state=nothing').id).toBe('both')
    expect(previewStateOf('').id).toBe('both')
  })

  it('has an address of its own for every state', () => {
    expect(new Set(ids).size).toBe(ids.length)
  })

  it('steps through every state and around the ends', () => {
    let state = previewStateOf('')
    const seen = ids.map(() => {
      const { id } = state
      state = stepFrom(state, 1)
      return id
    })
    expect(seen).toEqual(ids)
    expect(state.id).toBe(ids[0])
    expect(stepFrom(state, -1).id).toBe(ids.at(-1))
  })
})
