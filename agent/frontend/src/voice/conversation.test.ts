import type { ListenOptions, SpeechEvent } from '@brxsys/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChosenRecognizer } from '../api'

const voice = vi.hoisted(() => ({
  recognizer: vi.fn(),
  heard: vi.fn(async () => {}),
  turn: vi.fn(async () => {}),
  cancel: vi.fn(async () => {}),
  // Nothing comes, for as long as the panel is open.
  events: () => new Promise(() => {}),
}))
const listen = vi.hoisted(() => vi.fn())
vi.mock('../api', () => ({ api: { voice }, ApiError: class extends Error {}, isTransient: () => false }))
vi.mock('../session', () => ({ session: { token: async () => 'token' } }))
vi.mock('@brxsys/client', () => ({ listen }))

const { VoiceConversation } = await import('./conversation')

const chosen = (languages: string[]): ChosenRecognizer => ({
  provider: 'stt', model: 'm', ready: { id: 'm', name: 'M', languages, interim: false }, problem: null,
})

/** What the page listens with now, as the client gives it. */
let line: ListenOptions
const stop = vi.fn(() => line.onEnd(null))
const say = (event: SpeechEvent) => line.onEvent(event)
const phrase = (text: string, end: number, last = true): SpeechEvent => ({ type: 'phrase', text, start: end - 500, end, took: 300, last })

async function talk(recognizer: ChosenRecognizer | null) {
  voice.recognizer.mockResolvedValue(recognizer)
  const conversation = new VoiceConversation(1, { provider: 'p', model: 'm', effort: null })
  conversation.open()
  conversation.listen('hu')
  await vi.advanceTimersByTimeAsync(0)
  return conversation
}

beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('window', Object.assign(new EventTarget(), {
    setTimeout: (...args: Parameters<typeof setTimeout>) => setTimeout(...args),
    clearTimeout: (id: number) => clearTimeout(id),
  }))
  listen.mockImplementation((options: ListenOptions) => {
    line = options
    return { stop, abort: () => options.onEnd(null) }
  })
})
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.clearAllMocks()
})

describe('with a speech-to-text provider', () => {
  it('ends the turn only once all that was said has its text', async () => {
    const conversation = await talk(chosen(['en', 'hu', 'de']))
    expect(line.start).toEqual({ model: 'm' })
    say({ type: 'ready' })
    expect(conversation.getView().listening).toBe(true)
    say({ type: 'speech_started', at: Date.now() })
    say({ type: 'speech_ended', at: Date.now() + 500 })
    await vi.advanceTimersByTimeAsync(5_000)
    expect(conversation.getView().pending).toBe(true)
    expect(voice.turn).not.toHaveBeenCalled()

    // The quiet has lasted long enough by then.
    say(phrase('szia', Date.now()))
    await vi.advanceTimersByTimeAsync(10)
    expect(voice.heard).toHaveBeenCalledWith(1, expect.objectContaining({ text: 'szia', timing: expect.objectContaining({ took: 300 }) }))
    expect(voice.heard.mock.calls[0]).not.toHaveProperty([1, 'language'])
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })

  it('takes no phrase from a noise', async () => {
    const conversation = await talk(chosen(['en', 'hu']))
    say({ type: 'speech_started', at: Date.now() })
    say({ type: 'speech_ended', at: Date.now() + 300 })
    say(phrase('', Date.now() + 300))
    await vi.advanceTimersByTimeAsync(5_000)
    expect(conversation.getView()).toMatchObject({ pending: false, hearing: null, unsent: [] })
    expect(voice.heard).not.toHaveBeenCalled()
    expect(voice.turn).not.toHaveBeenCalled()
  })

  it('goes on in the other language, for a model that needs to know it', async () => {
    const conversation = await talk(chosen(['hu']))
    expect(line.start).toEqual({ model: 'm', language: 'hu' })
    conversation.listen('en')
    expect(stop).toHaveBeenCalledTimes(1)
    expect(line.start).toEqual({ model: 'm', language: 'en' })
    say(phrase('hi', Date.now()))
    await vi.advanceTimersByTimeAsync(0)
    expect(voice.heard).toHaveBeenCalledWith(1, expect.objectContaining({ language: 'en' }))
  })

  it('says why it can’t listen, and nothing else does instead', async () => {
    const Recognition = vi.fn()
    Object.assign(window, { SpeechRecognition: Recognition })
    const conversation = await talk({ ...chosen([]), ready: null, problem: 'It was removed.' })
    expect(conversation.getView()).toMatchObject({ problem: 'provider', problemMessage: 'It was removed.' })

    // It's asked again for each try.
    voice.recognizer.mockResolvedValue(chosen(['en', 'hu']))
    conversation.listen('hu')
    await vi.advanceTimersByTimeAsync(0)
    expect(conversation.getView().problem).toBeNull()
    say({ type: 'speech_started', at: Date.now() })
    line.onEnd({ kind: 'lost' })
    expect(conversation.getView()).toMatchObject({ problem: 'lost', pending: false, listening: false })

    voice.recognizer.mockRejectedValue(new Error('down'))
    conversation.listen('hu')
    await vi.advanceTimersByTimeAsync(0)
    expect(conversation.getView()).toMatchObject({ problem: 'setting', problemMessage: 'down' })
    expect(Recognition).not.toHaveBeenCalled()
  })

  it('keeps what was said last when it’s closed', async () => {
    const conversation = await talk(chosen(['en', 'hu']))
    say({ type: 'speech_started', at: Date.now() })
    stop.mockImplementationOnce(() => {
      say(phrase('last', Date.now()))
      line.onEnd(null)
    })
    await conversation.close()
    expect(voice.heard).toHaveBeenCalledTimes(1)
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })
})

describe('with the browser’s recognizer', () => {
  it('listens in the chosen language, and the turn ends after the last text', async () => {
    const recognition = { start: vi.fn(), stop: vi.fn(), abort: vi.fn(), lang: '' } as Record<string, unknown>
    Object.assign(window, { SpeechRecognition: function () { return recognition } })
    vi.stubGlobal('navigator', { userAgent: '' })
    const conversation = await talk(null)
    expect(conversation.getView().recognizer).toBeNull()
    expect(recognition).toMatchObject({ lang: 'hu-HU' })
    expect(recognition.start).toHaveBeenCalledTimes(1)
    expect(listen).not.toHaveBeenCalled()
    const result = (text: string, isFinal: boolean) => ({ results: [{ 0: { transcript: text }, isFinal }] })
    ;(recognition.onresult as (event: unknown) => void)(result('szia', true))
    await vi.advanceTimersByTimeAsync(900)
    expect(voice.heard).toHaveBeenCalledWith(1, expect.objectContaining({ text: 'szia', language: 'hu' }))
    expect(voice.turn).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(200)
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })
})
