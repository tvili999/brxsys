import { Resampler } from '@brxsys/client'
import { expect, it } from 'vitest'

/** How loud a tone is once it was resampled in pieces, and how many samples came. */
function resampled(from: number, hz: number) {
  const resampler = new Resampler(from, 16_000)
  const samples: number[] = []
  for (let at = 0; at < from; at += 128) {
    const piece = Float32Array.from({ length: Math.min(128, from - at) }, (_, i) => Math.sin((2 * Math.PI * hz * (at + i)) / from) / 2)
    samples.push(...resampler.add(piece))
  }
  const middle = samples.slice(4_000, 12_000)
  const rms = Math.sqrt(middle.reduce((sum, sample) => sum + sample ** 2, 0) / middle.length) / 32_768
  return { rms, count: samples.length }
}

it.each([48_000, 44_100, 16_000, 8_000])('keeps a voice as it is, from %i Hz', (from) => {
  const { rms, count } = resampled(from, 1_000)
  expect(rms).toBeCloseTo(0.5 / Math.SQRT2, 2)
  expect(Math.abs(count - 16_000)).toBeLessThan(100)
})

it('leaves out what 16 kHz can’t hold, rather than folding it into the voice', () => {
  expect(resampled(48_000, 11_000).rms).toBeLessThan(0.005)
})
