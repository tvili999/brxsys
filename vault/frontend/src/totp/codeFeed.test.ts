import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { IssuedCode } from '../api'
import { followCode, inGroups, type CodeState } from './codeFeed'

const issued = (code: string, expires_in = 30): IssuedCode => ({ code, expires_in, period: 30 })

function follow(...answers: (IssuedCode | Error)[]) {
  const load = vi.fn(async () => {
    const answer = answers.shift()
    if (!answer) return new Promise<IssuedCode>(() => {})
    if (answer instanceof Error) throw answer
    return answer
  })
  const states: CodeState[] = []
  const feed = followCode(load, (state) => states.push(state))
  feed.resume()
  return { load, states, feed, last: () => states.at(-1) }
}

beforeEach(() => void vi.useFakeTimers())
afterEach(() => void vi.useRealTimers())

it('counts down from the seconds the server gave, once a second', async () => {
  const { states } = follow(issued('492039', 12))
  expect(states).toEqual([{ status: 'loading' }])
  await vi.advanceTimersByTimeAsync(2_000)
  expect(states.slice(1)).toEqual(
    [12, 11, 10].map((secondsLeft) => ({ status: 'current', code: '492039', secondsLeft, period: 30 })),
  )
})

it('asks for the next code when one runs out, and not before', async () => {
  const { load, states, last } = follow(issued('492039', 3), issued('118204'))
  await vi.advanceTimersByTimeAsync(2_999)
  expect(load).toHaveBeenCalledTimes(1)
  await vi.advanceTimersByTimeAsync(1)
  expect(load).toHaveBeenCalledTimes(2)
  expect(states.at(-2)).toEqual({ status: 'replacing', code: '492039', secondsLeft: 0, period: 30 })
  expect(last()).toEqual({ status: 'current', code: '118204', secondsLeft: 30, period: 30 })
})

it('says why it failed, and goes on after a retry', async () => {
  const error = new Error('no connection')
  const { load, feed, last } = follow(issued('492039', 1), error, issued('118204'))
  await vi.advanceTimersByTimeAsync(1_000)
  expect(last()).toEqual({ status: 'failed', error })
  feed.retry()
  expect(load).toHaveBeenCalledTimes(3)
  expect(last()).toEqual({ status: 'loading' })
  await vi.advanceTimersByTimeAsync(0)
  expect(last()).toMatchObject({ status: 'current', code: '118204' })
})

it('tries again by itself after a failure, and shows the error until it works', async () => {
  const error = new Error('no connection')
  const { load, states, last } = follow(error, error, issued('118204'))
  await vi.advanceTimersByTimeAsync(4_999)
  expect(load).toHaveBeenCalledTimes(1)
  await vi.advanceTimersByTimeAsync(5_000)
  expect(load).toHaveBeenCalledTimes(2)
  expect(states.slice(1)).toEqual([{ status: 'failed', error }, { status: 'failed', error }])
  await vi.advanceTimersByTimeAsync(1)
  expect(last()).toMatchObject({ status: 'current', code: '118204' })
  await vi.advanceTimersByTimeAsync(29_000)
  expect(load).toHaveBeenCalledTimes(3)
})

it('does not try again by itself while it is paused', async () => {
  const { load, feed } = follow(new Error('no connection'))
  await vi.advanceTimersByTimeAsync(1_000)
  feed.pause()
  await vi.advanceTimersByTimeAsync(60_000)
  expect(load).toHaveBeenCalledTimes(1)
})

it('takes an answer without a code for a failure', async () => {
  for (const answer of [{ code: '1' }, { value: 'hunter2' }, { code: '492039', expires_in: 5 }]) {
    const { feed, last } = follow(answer as unknown as IssuedCode, issued('118204'))
    await vi.advanceTimersByTimeAsync(0)
    expect(last()).toMatchObject({ status: 'failed' })
    await vi.advanceTimersByTimeAsync(5_000)
    expect(last()).toMatchObject({ status: 'current', code: '118204' })
    feed.pause()
  }
})

it('asks only once when retried twice', async () => {
  const { load, feed } = follow(new Error('no connection'))
  await vi.advanceTimersByTimeAsync(0)
  feed.retry()
  feed.retry()
  expect(load).toHaveBeenCalledTimes(2)
})

it('asks again when the clock of the device jumps either way', async () => {
  for (const jump of [-3_600_000, 3_600_000]) {
    const { load, feed, last } = follow(issued('492039'), issued('118204'))
    await vi.advanceTimersByTimeAsync(0)
    vi.setSystemTime(Date.now() + jump)
    await vi.advanceTimersByTimeAsync(1_000)
    expect(load).toHaveBeenCalledTimes(2)
    expect(last()).toMatchObject({ status: 'current', code: '118204' })
    feed.pause()
  }
})

it('does not ask in a loop for a code that has just run out', async () => {
  const { load } = follow(issued('492039', 0), issued('118204'))
  await vi.advanceTimersByTimeAsync(999)
  expect(load).toHaveBeenCalledTimes(1)
})

it('asks nothing until it is started', async () => {
  const load = vi.fn(async () => issued('492039'))
  const feed = followCode(load, () => {})
  feed.retry()
  await vi.advanceTimersByTimeAsync(60_000)
  expect(load).not.toHaveBeenCalled()
})

it('says and asks nothing while it is paused, also when an answer was on its way', async () => {
  const { load, states, feed } = follow(issued('492039', 1), issued('118204'))
  feed.pause()
  feed.retry()
  await vi.advanceTimersByTimeAsync(60_000)
  expect(load).toHaveBeenCalledTimes(1)
  expect(states).toEqual([{ status: 'loading' }])
})

it('asks again after a pause, and does not offer the old code as the current one', async () => {
  const { load, states, feed, last } = follow(issued('492039'), issued('118204', 7))
  await vi.advanceTimersByTimeAsync(5_000)
  feed.pause()
  await vi.advanceTimersByTimeAsync(3_600_000)
  expect(load).toHaveBeenCalledTimes(1)
  feed.resume()
  feed.resume()
  expect(last()).toEqual({ status: 'replacing', code: '492039', secondsLeft: 0, period: 30 })
  await vi.advanceTimersByTimeAsync(0)
  expect(load).toHaveBeenCalledTimes(2)
  expect(states.at(-1)).toEqual({ status: 'current', code: '118204', secondsLeft: 7, period: 30 })
})

it('shows codes of every length in two groups', () => {
  expect(['492039', '4920391', '49203918'].map(inGroups)).toEqual(['492 039', '4920 391', '4920 3918'])
})
