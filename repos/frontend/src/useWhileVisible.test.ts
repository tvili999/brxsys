import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { whileVisible } from './useWhileVisible'

beforeEach(() => void vi.useFakeTimers())
afterEach(() => void vi.useRealTimers())

function start(call: () => unknown) {
  const page = Object.assign(new EventTarget(), { hidden: false })
  const stop = whileVisible(30_000, call, page as unknown as Document)
  const show = (visible: boolean) => {
    page.hidden = !visible
    page.dispatchEvent(new Event('visibilitychange'))
  }
  return { show, stop }
}

it('asks only while the page is in sight, and at once when it’s back', async () => {
  const call = vi.fn()
  const { show, stop } = start(call)
  await vi.advanceTimersByTimeAsync(60_000)
  expect(call).toHaveBeenCalledTimes(2)
  show(false)
  await vi.advanceTimersByTimeAsync(300_000)
  expect(call).toHaveBeenCalledTimes(2)
  show(true)
  show(false)
  show(true)
  expect(call).toHaveBeenCalledTimes(3)
  stop()
  show(false)
  await vi.advanceTimersByTimeAsync(60_000)
  show(true)
  expect(call).toHaveBeenCalledTimes(3)
})

it('doesn’t ask again before there’s an answer', async () => {
  let answer = () => {}
  const call = vi.fn(() => new Promise<void>((done) => (answer = done)))
  const { stop } = start(call)
  await vi.advanceTimersByTimeAsync(90_000)
  expect(call).toHaveBeenCalledTimes(1)
  answer()
  await vi.advanceTimersByTimeAsync(30_000)
  expect(call).toHaveBeenCalledTimes(2)
  stop()
})
