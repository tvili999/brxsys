/** How many samples of the source are looked at on each side of a new one, at its rate or the lower one. */
const HALF_WIDTH = 16

/**
 * Turns sound that comes in pieces into another sample rate, as 16-bit samples. (Firefox can't record
 * at a rate of one's choice.) What's above the new rate's range is filtered out, or it would be heard
 * as noise.
 */
export class Resampler {
  private readonly step: number
  private readonly reach: number
  private readonly cutoff: number
  /** The filter at each distance from a new sample, for the places between two old ones. */
  private readonly filters = new Map<number, Float32Array>()
  /** What the next samples need of the sound before; silence at the start. */
  private rest: Float32Array
  /** Where the next new sample is, counted in new ones; and where `rest` starts, in old ones. */
  private next = 0
  private start: number

  constructor(from: number, to: number) {
    this.step = from / to
    // A little under the lower rate's limit, as the filter isn't a sharp one.
    this.cutoff = Math.min(1, to / from) * 0.92
    this.reach = Math.ceil(HALF_WIDTH * Math.max(1, from / to))
    this.rest = new Float32Array(this.reach)
    this.start = -this.reach
  }

  add(piece: Float32Array): Int16Array<ArrayBuffer> {
    const sound = new Float32Array(this.rest.length + piece.length)
    sound.set(this.rest)
    sound.set(piece, this.rest.length)
    const end = this.start + sound.length
    const samples: number[] = []
    for (; ; this.next++) {
      const at = this.next * this.step
      const before = Math.floor(at)
      if (before + this.reach >= end) break
      const filter = this.filterAt(at - before)
      const from = before - this.reach + 1 - this.start
      let sum = 0
      for (let i = 0; i < filter.length; i++) sum += filter[i] * sound[from + i]
      samples.push(Math.round(Math.max(-1, Math.min(1, sum)) * 32_767))
    }
    const needed = Math.floor(this.next * this.step) - this.reach + 1
    this.rest = sound.slice(Math.max(0, needed - this.start))
    this.start = end - this.rest.length
    return Int16Array.from(samples)
  }

  /** A windowed sinc. The rates in use have few distances, so each filter is made once. */
  private filterAt(distance: number): Float32Array {
    const key = Math.round(distance * 4096)
    const known = this.filters.get(key)
    if (known) return known
    const filter = new Float32Array(2 * this.reach)
    let sum = 0
    for (let i = 0; i < filter.length; i++) {
      const x = i - this.reach + 1 - key / 4096
      const angle = Math.PI * x * this.cutoff
      const window = 0.5 + 0.5 * Math.cos((Math.PI * x) / (this.reach + 1))
      filter[i] = (x === 0 ? 1 : Math.sin(angle) / angle) * window
      sum += filter[i]
    }
    for (let i = 0; i < filter.length; i++) filter[i] /= sum
    this.filters.set(key, filter)
    return filter
  }
}
