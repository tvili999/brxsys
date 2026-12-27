import { Resampler } from './resample'

/** The sample rate of the speech-to-text provider API (see `provider-stt/provider-api`). */
const SAMPLE_RATE = 16_000
/** How many samples the page gets of the microphone at once: some 40 ms. */
const PIECE = 2_048
/** How much audio may wait for the connection, in bytes: 10 s. With more, it's lost. */
const MAX_WAITING_BYTES = 10 * 2 * SAMPLE_RATE
/** How long the last phrases may take after the end, in ms. */
const STOP_MS = 8_000

/** What's heard, as the provider API tells it, but with times by this page's clock (`Date.now()`). */
export type SpeechEvent =
  /** The model is loaded. What was said before is recognized too. `one_voice`: it listens only to the
   * voice it was given a sample of. */
  | { type: 'ready'; one_voice?: boolean }
  | { type: 'speech_started'; at: number }
  | { type: 'speech_ended'; at: number }
  /** What's understood so far of the phrase that comes next. */
  | { type: 'interim'; text: string }
  /** Somebody else spoke than the one it listens to; `score`: how alike the voices were at most, from 0 to
   * 1, where it was looked at. */
  | { type: 'ignored'; start: number; end: number; score?: number }
  /** `took`: how long recognizing it took, in ms. `last`: of this stretch of speech; its text may be
   * empty. */
  | { type: 'phrase'; text: string; language?: string; start: number; end: number; took: number; last: boolean }

/** Why listening stopped by itself:
 * - `refused`: the browser or the user doesn't let the page use the microphone;
 * - `insecure`: the browser gives microphones only to pages on HTTPS or localhost;
 * - `no-microphone`: there's none, or it can't be used;
 * - `lost`: the connection broke;
 * - `provider`: the provider gave up, with why in `message`. */
export type SpeechProblem =
  | { kind: 'refused' | 'insecure' | 'no-microphone' | 'lost' }
  | { kind: 'provider'; code: string; message: string }

export type ListenOptions = {
  /** Where to listen, relative to the page: a provider's `stt/v1/listen`, or a backend's that passes it
   * on. */
  url: string
  /** The user's token, as `session.token` gives it. */
  token: () => Promise<string | null>
  /** The provider API's first message, but for its type: the model and the language. */
  start: { model: string; language?: string }
  onEvent: (event: SpeechEvent) => void
  /** Each piece of sound the microphone heard, as it's sent: 16-bit samples, 16,000 a second. */
  onSound?: (sound: Int16Array<ArrayBuffer>) => void
  /** Called once, after the last event; without a problem when it was told to stop. */
  onEnd: (problem: SpeechProblem | null) => void
}

export type Listening = {
  /** Muted, it hears only silence, and stays connected: for while the page itself makes sounds. What was
   * said before still comes. */
  mute: (muted: boolean) => void
  /** Tells a model that listens to one voice that a short answer is likely in the next so many ms. */
  expect: (ms: number) => void
  /** Lets go of the microphone, and ends once what was said until now came as phrases. */
  stop: () => void
  /** Ends at once: what isn't recognized yet is lost. */
  abort: () => void
}

/** Sends the microphone's sound to a speech-to-text provider as it's spoken, until it's stopped. */
export function listen({ url, token, start, onEvent, onSound: onPiece, onEnd }: ListenOptions): Listening {
  let ended = false
  let stopping = false
  let muted = false
  let oneVoice = false
  let microphone: Microphone | null = null
  let socket: WebSocket | null = null
  let timer: ReturnType<typeof setTimeout> | undefined
  /** What was said before the connection was there. */
  let waiting: Int16Array<ArrayBuffer>[] = []
  let waitingBytes = 0
  let samples = 0
  /** When the first sample was heard, by this page's clock and the newest one's place. */
  let began = Date.now()

  const end = (problem: SpeechProblem | null) => {
    if (ended) return
    ended = true
    clearTimeout(timer)
    waiting = []
    microphone?.close()
    socket?.close()
    onEnd(problem)
  }

  const onSound = (sound: Int16Array<ArrayBuffer>) => {
    if (ended || stopping || sound.length === 0) return
    // Silence rather than nothing: the times count from the first sample.
    if (muted) sound.fill(0)
    onPiece?.(sound)
    // Told of it, the page may have ended it.
    if (ended || stopping) return
    samples += sound.length
    began = Date.now() - (samples * 1000) / SAMPLE_RATE
    if (socket?.readyState === WebSocket.OPEN) {
      // A connection that's gone may take minutes to say so, but takes nothing any more.
      if (socket.bufferedAmount > MAX_WAITING_BYTES) end({ kind: 'lost' })
      else socket.send(sound)
      return
    }
    waiting.push(sound)
    waitingBytes += sound.byteLength
    if (waitingBytes > MAX_WAITING_BYTES) end({ kind: 'lost' })
  }

  const onMessage = ({ data }: MessageEvent) => {
    if (ended || typeof data !== 'string') return
    const event = JSON.parse(data) as SpeechEvent | { type: 'error'; code: string; message: string }
    const at = (ms: number) => Math.round(began + ms)
    switch (event.type) {
      case 'error':
        return end({ kind: 'provider', code: event.code, message: event.message })
      case 'speech_started':
      case 'speech_ended':
        return onEvent({ type: event.type, at: at(event.at) })
      case 'phrase':
      case 'ignored':
        return onEvent({ ...event, start: at(event.start), end: at(event.end) })
      case 'ready':
        oneVoice = event.one_voice ?? false
        return onEvent(event)
      case 'interim':
        return onEvent(event)
    }
  }

  const connect = async () => {
    const address = new URL(url, window.location.href)
    address.protocol = address.protocol === 'https:' ? 'wss:' : 'ws:'
    // Browsers can't set headers on a WebSocket. The system takes the token out of the URL.
    const value = await token()
    if (value) address.searchParams.set('token', value)
    if (ended) return
    socket = new WebSocket(address)
    socket.onopen = () => {
      socket!.send(JSON.stringify({ type: 'start', ...start }))
      for (const sound of waiting) socket!.send(sound)
      waiting = []
      if (stopping) finish()
    }
    socket.onmessage = onMessage
    socket.onclose = () => end(stopping ? null : { kind: 'lost' })
  }

  const finish = () => socket?.send(JSON.stringify({ type: 'stop' }))

  openMicrophone(onSound, () => end({ kind: 'no-microphone' })).then(
    (opened) => {
      microphone = opened
      if (ended || stopping) opened.close()
      else connect().catch(() => end({ kind: 'lost' }))
    },
    (problem: SpeechProblem) => end(problem),
  )

  return {
    mute: (on) => {
      muted = on
    },
    expect: (ms) => {
      if (oneVoice && !ended && !stopping) socket?.send(JSON.stringify({ type: 'expect', ms }))
    },
    stop: () => {
      if (ended || stopping) return
      stopping = true
      // Nothing was heard yet.
      if (!microphone) return end(null)
      microphone.close()
      timer = setTimeout(() => end(null), STOP_MS)
      if (socket?.readyState === WebSocket.OPEN) finish()
    },
    abort: () => end(null),
  }
}

export type Microphone = {
  /** Its sound without the page's own, as far as the browser can cancel that. */
  track: MediaStreamTrack
  close: () => void
}

/** Runs in the audio thread: hands the sound over in pieces. */
const WORKLET = `registerProcessor('pieces', class extends AudioWorkletProcessor {
  piece = new Float32Array(${PIECE})
  length = 0
  process([[channel]]) {
    if (!channel) return true
    this.piece.set(channel, this.length)
    this.length += channel.length
    if (this.length === ${PIECE}) {
      this.port.postMessage(this.piece)
      this.length = 0
    }
    return true
  }
})`

/** Opens the microphone, asking the user if it's needed, and gives its sound in pieces of some 40 ms:
 * 16-bit samples, 16,000 a second. Rejects with a `SpeechProblem`. `onLost`: it was unplugged, or the
 * user took it back. */
export async function openMicrophone(onSound: (sound: Int16Array<ArrayBuffer>) => void, onLost: () => void): Promise<Microphone> {
  const problem = (kind: 'refused' | 'insecure' | 'no-microphone'): SpeechProblem => ({ kind })
  if (!window.isSecureContext || !navigator.mediaDevices) throw problem('insecure')
  let stream: MediaStream
  try {
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    })
  } catch (err) {
    throw problem(err instanceof DOMException && err.name === 'NotAllowedError' ? 'refused' : 'no-microphone')
  }
  const context = new AudioContext()
  const close = () => {
    for (const track of stream.getTracks()) track.stop()
    if (context.state !== 'closed') void context.close()
  }
  const module = URL.createObjectURL(new Blob([WORKLET], { type: 'text/javascript' }))
  try {
    await context.audioWorklet.addModule(module)
    const resampler = new Resampler(context.sampleRate, SAMPLE_RATE)
    const pieces = new AudioWorkletNode(context, 'pieces', { numberOfOutputs: 1, channelCount: 1, channelCountMode: 'explicit' })
    pieces.port.onmessage = ({ data }: MessageEvent<Float32Array>) => onSound(resampler.add(data))
    // It gives no sound, but only what leads to the output runs everywhere.
    context.createMediaStreamSource(stream).connect(pieces).connect(context.destination)
    // Not told of when the page itself stops it.
    for (const track of stream.getTracks()) track.onended = onLost
    await context.resume()
  } catch {
    close()
    throw problem('no-microphone')
  } finally {
    URL.revokeObjectURL(module)
  }
  return { track: stream.getAudioTracks()[0], close }
}
