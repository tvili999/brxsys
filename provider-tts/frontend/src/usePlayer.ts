import { useCallback, useEffect, useRef, useState } from 'react'
import { speak, type Voice } from './api'

export type Playing = { id: string; state: 'loading' | 'playing' }

/** Plays the voices' samples, one at a time. */
export function usePlayer(onError: (id: string, err: unknown) => void) {
  const [playing, setPlaying] = useState<Playing | null>(null)
  const current = useRef<{ abort: AbortController; audio: AudioContext } | null>(null)

  const stop = useCallback(() => {
    const was = current.current
    if (!was) return
    current.current = null
    was.abort.abort()
    void was.audio.close()
    setPlaying(null)
  }, [])
  useEffect(() => stop, [stop])

  const play = async (voice: Voice) => {
    stop()
    // Made and started in the click itself: Safari lets a page make sound only then, and the speech
    // comes later.
    let audio: AudioContext
    try {
      audio = new AudioContext()
    } catch (err) {
      onError(voice.id, err)
      return
    }
    // It's refused when the context is closed first, by a quick stop.
    audio.resume().catch(() => {})
    const abort = new AbortController()
    const mine = { abort, audio }
    current.current = mine
    setPlaying({ id: voice.id, state: 'loading' })
    try {
      const file = await speak(voice.id, voice.sample, abort.signal)
      const buffer = await audio.decodeAudioData(file)
      if (current.current !== mine) return
      const source = audio.createBufferSource()
      source.buffer = buffer
      source.connect(audio.destination)
      source.onended = () => {
        if (current.current === mine) stop()
      }
      source.start()
      setPlaying({ id: voice.id, state: 'playing' })
    } catch (err) {
      // Stopped, not failed.
      if (current.current !== mine) return
      stop()
      onError(voice.id, err)
    }
  }

  return { playing, play, stop }
}
