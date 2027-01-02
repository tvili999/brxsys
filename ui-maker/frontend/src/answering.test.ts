import { describe, expect, it, vi, type Mock } from 'vitest'
import { createAnswering } from './answering'

const schema = { type: 'object', properties: { pick: { type: 'integer' } }, required: ['pick'] }
const create = (send: Mock<(answer: unknown) => Promise<void>> = vi.fn(async () => {})) => ({ send, answering: createAnswering(schema, send) })

describe('answering a UI', () => {
  it('sends what fits, once, and only when the user did it', async () => {
    const { send, answering } = create()
    expect(await answering.submit({ pick: 1 }, false)).toMatch('Only you can answer')
    expect(await answering.submit({ pick: 'x' }, true)).toBe('“pick” must be a whole number')
    expect(send).not.toHaveBeenCalled()

    const taken = answering.submit({ pick: 1 }, true)
    expect(answering.getState()).toEqual({ kind: 'sending' })
    expect(await answering.submit({ pick: 2 }, true)).toBe('It’s answered already')
    expect(await taken).toBeNull()
    expect(answering.getState()).toEqual({ kind: 'answered', answer: { pick: 1 } })
    expect(send.mock.calls).toEqual([[{ pick: 1 }]])
  })

  it('can be sent again when the chat doesn’t take it', async () => {
    const { send, answering } = create(vi.fn().mockRejectedValueOnce(new Error('error 502')).mockResolvedValue(undefined))
    expect(await answering.submit({ pick: 1 }, true)).toBe('The answer couldn’t be sent: error 502')
    expect(answering.getState()).toEqual({ kind: 'open' })
    expect(await answering.submit({ pick: 1 }, true)).toBeNull()
    expect(send).toHaveBeenCalledTimes(2)
  })

  it('shows the answer from another page, also when it comes while one is sent here', async () => {
    let refuse: (why: Error) => void = () => {}
    const { answering } = create(vi.fn(() => new Promise<void>((_, reject) => (refuse = reject))))
    const sent = answering.submit({ pick: 1 }, true)
    answering.heard({ pick: 2 })
    refuse(new Error('it was answered already'))
    await sent
    expect(answering.getState()).toEqual({ kind: 'answered', answer: { pick: 2 } })
    expect(await answering.submit({ pick: 3 }, true)).toBe('It’s answered already')
  })
})
