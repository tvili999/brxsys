import { describe, expect, it, vi } from 'vitest'
import { ApiError } from '../api'
import { finishAtSystem, type Finished } from './finishAtSystem'

const CONNECTED: Finished = { outcome: 'connected' }
const noWait = async () => {}

function failing(...errors: Error[]) {
  const finish = vi.fn<() => Promise<Finished>>().mockResolvedValue(CONNECTED)
  errors.forEach((err) => finish.mockRejectedValueOnce(err))
  return finish
}

describe('finishAtSystem', () => {
  it('goes on after a restart of the system', async () => {
    const finish = failing(new TypeError('Failed to fetch'), new ApiError(502, 'HTTP 502'))
    expect(await finishAtSystem(finish, noWait)).toEqual(CONNECTED)
    expect(finish).toHaveBeenCalledTimes(3)
  })

  it("doesn't repeat what the system refused", async () => {
    for (const [status, failure] of [
      [403, 'not_in_group'],
      [503, 'unreachable'],
    ] as const) {
      const finish = failing(new ApiError(status, 'refused', failure))
      expect(await finishAtSystem(finish, noWait)).toEqual({ outcome: 'failed', failure })
      expect(finish).toHaveBeenCalledTimes(1)
    }
  })

  it('gives up when the system stays away', async () => {
    const finish = vi.fn().mockRejectedValue(new TypeError('Failed to fetch'))
    expect(await finishAtSystem(finish, noWait)).toEqual({
      outcome: 'failed',
      failure: 'system_unreachable',
    })
  })
})
