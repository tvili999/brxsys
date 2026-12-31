/** Turning a sentence into sound: with the browser's own voices, or a text-to-speech provider's, which
 * the backend passes it on to. */

import { api, isTransient } from '../api'
import type { Language } from './recognition'
import { LANGUAGE_NAMES } from './sentences'

/** A sentence that's ready to be heard. `play` resolves when it's over, also when it's aborted, and
 * rejects when it can't be heard; `onStart` tells when it begins to sound. Played again after it was
 * aborted, it goes on from there, or from its start where that's not possible. */
export type Clip = { play: (signal: AbortSignal, onStart: () => void) => Promise<void> }

/** How long the browser may take to list its voices, to start speaking, and for a sentence at most. */
const VOICES_MS = 2_000
const START_MS = 5_000
const spokenMs = (text: string) => 10_000 + text.length * 250

const BLOCKED = 'The browser didn’t let the page make a sound. Turn the spoken answers off and on again.'

/** The browser's voice for a language: its default one if that speaks it, and rather one on this device
 * than one the text is sent away for. Null without any. */
export async function browserVoice(language: Language): Promise<SpeechSynthesisVoice | null> {
  // Some webviews have none.
  const synthesis = window.speechSynthesis as SpeechSynthesis | undefined
  if (!synthesis) return null
  // The first time, they may come only a moment later.
  for (let waited = 0; synthesis.getVoices().length === 0 && waited < VOICES_MS; waited += 100) {
    await new Promise((resolve) => window.setTimeout(resolve, 100))
  }
  // Android writes `hu_HU`.
  const voices = synthesis.getVoices().filter(({ lang }) => lang.toLowerCase().split(/[-_]/)[0] === language)
  return voices.find((voice) => voice.default) ?? voices.find((voice) => voice.localService) ?? voices[0] ?? null
}

/** A sentence in the browser's voice. */
export async function browserClip(text: string, language: Language): Promise<Clip> {
  const voice = await browserVoice(language)
  if (!voice) {
    throw new Error(
      `This browser has no ${LANGUAGE_NAMES[language]} voice. Choose another one in the agent’s settings, under “Spoken answers”.`,
    )
  }
  // Paused, browsers' voices often don't go on: it's said again.
  return { play: (signal, onStart) => utter(text, voice, signal, onStart) }
}

function utter(text: string, voice: SpeechSynthesisVoice, signal: AbortSignal, onStart: () => void): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal.aborted) return resolve()
    const { speechSynthesis } = window
    const utterance = new SpeechSynthesisUtterance(text)
    utterance.voice = voice
    utterance.lang = voice.lang
    const end = (error?: string) => {
      window.clearTimeout(timer)
      signal.removeEventListener('abort', stop)
      utterance.onstart = utterance.onend = utterance.onerror = null
      if (error === undefined) resolve()
      else reject(new Error(error))
    }
    const stop = () => {
      end()
      speechSynthesis.cancel()
    }
    // Browsers don't always tell the end, or that they can't: it would never listen again.
    let timer = window.setTimeout(() => {
      end('The browser’s voice doesn’t speak.')
      speechSynthesis.cancel()
    }, START_MS)
    utterance.onstart = () => {
      window.clearTimeout(timer)
      timer = window.setTimeout(stop, spokenMs(text))
      onStart()
    }
    utterance.onend = () => end()
    utterance.onerror = ({ error }) => {
      if (error === 'canceled' || error === 'interrupted') end()
      else end(error === 'not-allowed' ? BLOCKED : `The browser’s voice failed: ${error}.`)
    }
    signal.addEventListener('abort', stop)
    speechSynthesis.speak(utterance)
  })
}

/** A WAV file's header alone: there was nothing to say in the text. */
const WAV_HEADER_BYTES = 44
/** How long the browser may take to let the page make sounds. */
const RESUME_MS = 2_000

/** How much of a sentence is heard again when it goes on after a pause, in seconds: a word or so. */
const AGAIN_S = 0.3

const isRunning = (context: AudioContext) => context.state === 'running'

/** Plays the providers' speech. */
export class Player {
  private context: AudioContext | null = null

  /** Lets the page make sounds: browsers allow it from a click, and the speech comes later. */
  unlock() {
    // Safari's own voices need it too: one that says nothing.
    window.speechSynthesis?.speak(new SpeechSynthesisUtterance(''))
    this.context ??= new AudioContext()
    // It's refused when it's closed first.
    this.context.resume().catch(() => {})
    return this.context
  }

  close() {
    void this.context?.close()
    this.context = null
  }

  /** A sentence in the voice the user chose for the language. */
  async clip(text: string, language: Language, signal: AbortSignal): Promise<Clip> {
    let file: ArrayBuffer
    try {
      file = await api.voice.speak(language, text, signal)
    } catch (err) {
      throw isTransient(err) ? new Error('The connection was lost.', { cause: err }) : err
    }
    if (file.byteLength <= WAV_HEADER_BYTES) return { play: async () => {} }
    const context = this.context ?? this.unlock()
    const buffer = await context.decodeAudioData(file)
    let from = 0
    return {
      play: async (signal, onStart) => {
        from = Math.max(0, (await this.play(context, buffer, from, signal, onStart)) - AGAIN_S)
      },
    }
  }

  /** Plays it from a place on, in seconds, and gives where it got to. */
  private async play(context: AudioContext, buffer: AudioBuffer, from: number, signal: AbortSignal, onStart: () => void) {
    if (!isRunning(context)) {
      const waited = new Promise((resolve) => window.setTimeout(resolve, RESUME_MS))
      await Promise.race([context.resume(), waited])
      if (!signal.aborted && !isRunning(context)) throw new Error(BLOCKED)
    }
    if (signal.aborted) return from
    const source = context.createBufferSource()
    source.buffer = buffer
    source.connect(context.destination)
    const began = context.currentTime
    await new Promise<void>((resolve) => {
      source.onended = () => resolve()
      signal.addEventListener('abort', () => {
        source.stop()
        resolve()
      }, { once: true })
      source.start(0, from)
      onStart()
    })
    return from + context.currentTime - began
  }
}
