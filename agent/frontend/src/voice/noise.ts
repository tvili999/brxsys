/** Tells sounds in the microphone from the quiet of the room, so that the spoken answer can pause at the
 * first one, before there are any words. */

/** A sound is this loud at least (1 is the loudest there is), and so many times louder than the room. */
const MIN_LEVEL = 0.01
const OVER_ROOM = 3
/** How long it lasts at least, in ms: a click of the keyboard is shorter. */
const MIN_MS = 100
/** It's over soon after it ends, however long it was. */
const MAX_MS = 200
/** How fast it gets used to a louder room: that long to take it for e times as loud, in ms. */
const ROOM_MS = 4_000
const MIN_ROOM = 0.0005

const SAMPLES_PER_MS = 16

/** How long a piece of the microphone's sound is, in ms. */
export const lengthOf = (sound: Int16Array) => sound.length / SAMPLES_PER_MS

function levelOf(sound: Int16Array): number {
  let sum = 0
  for (const sample of sound) sum += sample * sample
  return Math.sqrt(sum / Math.max(1, sound.length)) / 32_768
}

export class Noise {
  /** How loud the room is without anyone speaking. */
  private room = MIN_LEVEL / OVER_ROOM
  private loudMs = 0

  /** Hears the next piece, and tells whether there's a sound now. With `voice`, it may be a voice that
   * goes on, rather than the room. */
  add(sound: Int16Array, voice = false): boolean {
    const level = levelOf(sound)
    const ms = lengthOf(sound)
    const loud = level > Math.max(MIN_LEVEL, this.room * OVER_ROOM)
    this.loudMs = Math.max(0, Math.min(MAX_MS, this.loudMs + (loud ? ms : -ms)))
    this.room =
      level < this.room
        ? Math.max(MIN_ROOM, this.room + (level - this.room) * 0.3)
        : voice
          ? this.room
          : Math.min(level, this.room * Math.exp(ms / ROOM_MS))
    return this.loudMs >= MIN_MS
  }
}
