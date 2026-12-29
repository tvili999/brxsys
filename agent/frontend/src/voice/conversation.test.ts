import type { ListenOptions, SpeechEvent } from '@brxsys/client'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ChosenRecognizer, VoiceEvent, VoicePreferences, VoiceStreamEvent } from '../api'

const voice = vi.hoisted(() => ({
  recognizer: vi.fn(),
  heard: vi.fn(async () => {}),
  turn: vi.fn(async () => {}),
  cancel: vi.fn(async () => {}),
  cancelAction: vi.fn(async () => {}),
  forMe: vi.fn(async (_session: number, _call: number, _key: string) => {}),
  send: vi.fn(async () => null),
  preferences: vi.fn(),
  speak: vi.fn(),
  thread: vi.fn(),
  speaking: vi.fn(async (_session: number, _start: object) => {}),
  speakingPaused: vi.fn(async (_session: number, _key: string, _pause: object) => {}),
  speakingEnded: vi.fn(async (_session: number, _key: string, _end: object) => {}),
  // What `tell` says, for as long as the panel is open.
  events: vi.fn(),
}))
const listen = vi.hoisted(() => vi.fn())
const openMicrophone = vi.hoisted(() => vi.fn())
vi.mock('../api', () => ({ api: { voice }, ApiError: class extends Error {}, isTransient: () => false }))
vi.mock('../session', () => ({ session: { token: async () => 'token' } }))
vi.mock('@brxsys/client', () => ({ listen, openMicrophone }))

const { VoiceConversation } = await import('./conversation')
type VoiceConversationType = InstanceType<typeof VoiceConversation>

const chosen = (languages: string[]): ChosenRecognizer => ({
  provider: 'stt', model: 'm', ready: { id: 'm', name: 'M', languages, interim: false }, problem: null,
})

/** What the page listens with now, as the client gives it. */
let line: ListenOptions
const stop = vi.fn(() => line.onEnd(null))
const expectAnswer = vi.fn()
/** Sends the page something on the conversation's stream. */
let tell: (event: VoiceStreamEvent) => void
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
    return { stop, expect: expectAnswer, abort: () => options.onEnd(null) }
  })
  voice.events.mockImplementation(async function* () {
    const waiting: VoiceStreamEvent[] = []
    let wake = () => {}
    tell = (event) => {
      waiting.push(event)
      wake()
    }
    for (;;) {
      while (waiting.length > 0) yield waiting.shift()
      await new Promise<void>((resolve) => (wake = resolve))
    }
  })
})
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.clearAllMocks()
})

it('loads what was said before the draft that was sent last, a page at a time', async () => {
  const at = '2026-01-01T10:00:00.000Z'
  const heard = (id: number): VoiceEvent => ({ id, at, kind: 'heard', key: `k${id}`, text: `phrase ${id}` })
  const conversation = await talk(null)
  tell({ type: 'event', id: 50, at, kind: 'sent', text: 'Do it', through: 48 })
  tell({ type: 'ready', now: at, talk_with: 'model' })
  await vi.advanceTimersByTimeAsync(0)
  const older = () => conversation.getView().older
  expect(conversation.hasOlder(conversation.getView())).toBe(true)

  voice.thread.mockResolvedValueOnce({ events: [heard(40), heard(48)], has_more: true })
  await Promise.all([conversation.loadOlder(), conversation.loadOlder()])
  expect(voice.thread.mock.calls).toEqual([[1, 50]])
  voice.thread.mockRejectedValueOnce(new Error('gone'))
  await conversation.loadOlder()
  expect(older()).toMatchObject({ loading: false, error: 'gone' })
  voice.thread.mockResolvedValueOnce({ events: [heard(3)], has_more: false })
  await conversation.loadOlder()
  expect(voice.thread).toHaveBeenLastCalledWith(1, 40)
  expect(older().events.map(({ id }) => id)).toEqual([3, 40, 48])
  expect(conversation.hasOlder(conversation.getView())).toBe(false)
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

  it('shows when it listens to the user alone, and that it ignored somebody else', async () => {
    const conversation = await talk(chosen(['en', 'hu']))
    say({ type: 'ready', one_voice: true })
    expect(conversation.getView()).toMatchObject({ listening: true, oneVoice: true, ignoring: false })
    say({ type: 'ignored', start: 1_000, end: 3_000, score: 0.2 })
    say({ type: 'ignored', start: 4_000, end: 5_000 })
    expect(conversation.getView()).toMatchObject({
      ignoring: true,
      ignored: [{ start: 1_000, end: 3_000, score: 0.2 }, { start: 4_000, end: 5_000, score: null }],
      pending: false,
      unsent: [],
    })
    await vi.advanceTimersByTimeAsync(5_000)
    expect(conversation.getView().ignoring).toBe(false)
    expect(voice.cancel).not.toHaveBeenCalled()
    expect(voice.turn).not.toHaveBeenCalled()

    expect(line.url).toBe('api/voice/listen')
    conversation.hearEveryone(true)
    expect(line.url).toBe('api/voice/listen?everyone=true')
    say({ type: 'ready' })
    expect(conversation.getView()).toMatchObject({ everyone: true, oneVoice: false })
    // It's the user's choice until the panel is closed, not only for this connection.
    conversation.hearEveryone(false)
    expect(line.url).toBe('api/voice/listen')
  })

  it('isn’t told whom it hears by a connection that’s about to be replaced', async () => {
    const conversation = await talk(chosen(['en', 'hu']))
    say({ type: 'ready', one_voice: true })
    // Until what was said is recognized, the one before is still there.
    stop.mockImplementationOnce(() => {})
    conversation.hearEveryone(true)
    line.onEnd(null)
    const all = line
    stop.mockImplementationOnce(() => {})
    conversation.hearEveryone(false)
    say({ type: 'ready' })
    expect(conversation.getView()).toMatchObject({ everyone: false, ownVoice: true, oneVoice: false })
    all.onEnd(null)
    say({ type: 'ready', one_voice: true })
    expect(conversation.getView()).toMatchObject({ ownVoice: true, oneVoice: true })
  })

  it('goes on without the recording once it’s deleted', async () => {
    const conversation = await talk(chosen(['en', 'hu']))
    say({ type: 'ready', one_voice: true })
    line.onEnd({ kind: 'provider', code: 'voice_changed', message: 'Your recorded voice changed.' } as never)
    expect(listen).toHaveBeenCalledTimes(2)
    say({ type: 'ready' })
    expect(conversation.getView()).toMatchObject({ listening: true, oneVoice: false, problem: null })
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

describe('talking with the session', () => {
  const at = '2026-01-01T10:00:00.000Z'
  const send = async (event: object) => {
    tell({ type: 'event', at, ...event } as VoiceStreamEvent)
    await vi.advanceTimersByTimeAsync(0)
  }
  const news = (id: number, state = 'done') => send({ id, kind: 'session_news', state, text: 'It is fixed.' })
  const call = (id: number, through: number, more: object = {}) =>
    send({ id, kind: 'call_started', purpose: 'reply', through, provider: 'p', model: 'm', effort: null, branch: {}, ...more })
  const finished = (id: number, call: number, text: string) =>
    send({ id, kind: 'call_finished', call, purpose: 'reply', text, served_by: { provider: 'p', model: 'm' }, usage: null })
  const message = (id: number, call: number) =>
    send({ id, kind: 'action_started', call, name: 'send_message', through: 1, text: 'Fix the login.' })
  /** The panel is open, with these events from before. */
  const start = async (before: (() => Promise<void>)[] = []) => {
    const conversation = await talk(chosen(['en', 'hu']))
    say({ type: 'ready' })
    for (const event of before) await event()
    tell({ type: 'ready', now: at, talk_with: 'session' })
    await vi.advanceTimersByTimeAsync(0)
    return conversation
  }

  it('has the news told by itself once it’s quiet, and only once', async () => {
    await start()
    await news(1)
    // The user began to talk before it was quiet for long enough.
    await vi.advanceTimersByTimeAsync(1_000)
    say({ type: 'speech_started', at: Date.now() })
    await vi.advanceTimersByTimeAsync(5_000)
    expect(voice.turn).not.toHaveBeenCalled()
    say({ type: 'speech_ended', at: Date.now() })
    say(phrase('', Date.now()))
    await vi.advanceTimersByTimeAsync(1_900)
    expect(voice.turn).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(200)
    expect(voice.turn).toHaveBeenCalledTimes(1)
    await call(2, 0, { news: 1 })
    await finished(3, 2, 'It is done.')
    await vi.advanceTimersByTimeAsync(10_000)
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })

  it('leaves the user time after an answer before it tells the news', async () => {
    await start()
    await send({ id: 1, kind: 'heard', key: 'k', text: 'hi' })
    await call(2, 1)
    await vi.advanceTimersByTimeAsync(5_000)
    await news(3)
    await finished(4, 2, 'Hello.')
    voice.turn.mockClear()
    await vi.advanceTimersByTimeAsync(1_900)
    expect(voice.turn).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(200)
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })

  it('doesn’t tell news from before it was opened', async () => {
    await start([() => news(1)])
    await vi.advanceTimersByTimeAsync(5_000)
    expect(voice.turn).not.toHaveBeenCalled()
    await news(2)
    await vi.advanceTimersByTimeAsync(5_000)
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })

  it('has no draft to wait for', async () => {
    await start()
    await send({ id: 1, kind: 'heard', key: 'k', text: 'hi' })
    await call(2, 1)
    await finished(3, 2, 'Hello.')
    voice.turn.mockClear()
    await vi.advanceTimersByTimeAsync(5_000)
    expect(voice.turn).not.toHaveBeenCalled()
  })

  it('has a message that was held counted down again after a noise', async () => {
    await start()
    await send({ id: 1, kind: 'heard', key: 'k', text: 'Fix the login.' })
    await call(2, 1)
    await finished(3, 2, 'I pass it on.')
    await message(4, 2)
    voice.turn.mockClear()
    voice.cancel.mockClear()
    say({ type: 'speech_started', at: Date.now() })
    await vi.advanceTimersByTimeAsync(0)
    expect(voice.cancel).toHaveBeenCalledTimes(1)
    await send({ id: 5, kind: 'action_held', action: 4 })
    say({ type: 'speech_ended', at: Date.now() })
    say(phrase('', Date.now()))
    await vi.advanceTimersByTimeAsync(1_100)
    expect(voice.turn).toHaveBeenCalledTimes(1)
    expect(voice.cancel).toHaveBeenCalledTimes(1)
  })

  it('leaves a message to the page where the user talks on, unless that’s gone', async () => {
    await start()
    await send({ id: 1, kind: 'heard', key: 'theirs', text: 'Fix the login.' })
    await call(2, 1)
    await finished(3, 2, 'I pass it on.')
    await message(4, 2)
    voice.turn.mockClear()
    await vi.advanceTimersByTimeAsync(10_000)
    await send({ id: 5, kind: 'action_held', action: 4 })
    await news(6)
    await vi.advanceTimersByTimeAsync(19_000)
    expect(voice.turn).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(2_000)
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })

  it('still talks with the session when its answer fails', async () => {
    const conversation = await start()
    await send({ id: 1, kind: 'heard', key: 'k', text: 'hi' })
    await call(2, 1, { branch: undefined })
    expect(conversation.getView().talkWith).toBe('session')
    await send({ id: 3, kind: 'call_started', purpose: 'draft', through: 1, provider: 'p', model: 'm', effort: null })
    expect(conversation.getView().talkWith).toBe('model')
  })

  it('tells the page that a message was sent, but not for one from before', async () => {
    const conversation = await start([() => send({ id: 1, kind: 'message_sent', action: 0, text: 'Old', through: 0, queued: false })])
    const onSent = vi.fn()
    conversation.sendWith({ provider: 'p', model: 'm', effort: null }, onSent)
    expect(onSent).not.toHaveBeenCalled()
    await send({ id: 2, kind: 'message_sent', action: 1, text: 'New', through: 0, queued: true })
    expect(onSent.mock.calls).toEqual([[null]])
  })
})

describe('reading the answers aloud', () => {
  /** What the browser's voice is saying: `end` when it's over. */
  type Utterance = { text: string; voice: { name: string }; onstart?: () => void; onend?: (() => void) | null }
  let saying: Utterance[]
  const cancelSpeech = vi.fn(() => void (saying = []))
  const voices = (...langs: string[]) => langs.map((lang) => ({ lang, name: lang, default: false, localService: true }))
  /** What providers' voices play. */
  let playing: { onended?: () => void; stop: () => void; text: string; from: number }[]
  /** The time of the audio, in seconds. */
  let clock = 0

  const settle = () => vi.advanceTimersByTimeAsync(1)
  const at = new Date().toISOString()
  let id = 0
  type New<T> = T extends unknown ? Omit<T, 'id' | 'at'> : never
  const event = async (event: New<VoiceEvent>) => {
    tell({ type: 'event', id: ++id, at, ...event } as VoiceStreamEvent)
    await settle()
    return id
  }
  const prefer = (changes: Partial<VoicePreferences> = {}) =>
    voice.preferences.mockResolvedValue({ language: null, audio_notice_seen: true, speak: true, voices: { hu: null, en: null }, ...changes })
  /** The user said something here, and the model answers it, with the call that's returned. */
  const ask = async (key?: string) => {
    if (!key) {
      say(phrase('hi', Date.now()))
      await settle()
      key = (voice.heard.mock.calls.at(-1) as unknown as [number, { key: string }])[1].key
    }
    const through = await event({ kind: 'heard', key, text: 'hi' })
    return event({ kind: 'call_started', purpose: 'reply', through, provider: 'p', model: 'm', effort: null })
  }
  const write = async (call: number, text: string) => {
    tell({ type: 'text', call, text, whole: false })
    await settle()
  }
  const finish = (call: number, text: string) =>
    event({ kind: 'call_finished', call, purpose: 'reply', text, served_by: { provider: 'p', model: 'm' }, usage: null })
  const start = async () => {
    const conversation = await talk(chosen(['en', 'hu']))
    say({ type: 'ready' })
    conversation.setSpeak(true)
    await settle()
    saying = []
    return conversation
  }
  const texts = () => saying.map(({ text }) => text)
  const endSentence = async () => {
    saying.shift()!.onend?.()
    await settle()
  }
  const ends = () => voice.speakingEnded.mock.calls.map(([, , end]) => end)

  beforeEach(() => {
    saying = []
    playing = []
    clock = 0
    id = 0
    prefer()
    vi.stubGlobal('SpeechSynthesisUtterance', class { text: string; constructor(text: string) { this.text = text } })
    vi.stubGlobal('AudioContext', class {
      state = 'running'
      get currentTime() { return clock }
      resume = async () => {}
      close = async () => {}
      decodeAudioData = async (file: ArrayBuffer) => new TextDecoder().decode(file).trim()
      createBufferSource() {
        const source = { buffer: '', text: '', from: 0, connect: () => {}, stop: () => void (playing = []), start: (_: number, from: number) => {
          source.from = from
          source.text = source.buffer
          playing.push(source)
        } }
        return source
      }
    })
    Object.assign(window, {
      speechSynthesis: {
        getVoices: () => voices('en-US', 'hu_HU'),
        speak: (utterance: Utterance) => {
          saying.push(utterance)
          utterance.onstart?.()
        },
        cancel: cancelSpeech,
      },
    })
  })

  it('is silent until it’s turned on, and then reads what’s being written', async () => {
    const conversation = await talk(chosen(['en', 'hu']))
    const call = await ask()
    await write(call, 'It is one. And ')
    expect(texts()).toEqual([])
    conversation.setSpeak(true)
    await settle()
    expect(texts()).toContain('It is one.')
    expect(conversation.getView().state.calls.reply?.text).toBe('It is one. And ')
    conversation.setSpeak(false)
    expect(cancelSpeech).toHaveBeenCalledTimes(1)
    await settle()
    expect(ends()).toEqual([expect.objectContaining({ by: 'off', text: 'It is one.' })])
  })

  it('reads sentence by sentence, in the language of the answer', async () => {
    const conversation = await start()
    const call = await ask()
    await write(call, 'Ez az első. Ez ')
    expect(saying.map(({ text, voice }) => [text, voice.name])).toEqual([['Ez az első.', 'hu_HU']])
    expect(conversation.getView().speaking).toBe(true)
    await finish(call, 'Ez az első. Ez a második?')
    expect(texts()).toEqual(['Ez az első.'])
    await endSentence()
    expect(texts()).toEqual(['Ez a második?'])
    await endSentence()
    // The room may still echo.
    await vi.advanceTimersByTimeAsync(300)
    expect(conversation.getView().speaking).toBe(true)
    await vi.advanceTimersByTimeAsync(200)
    expect(conversation.getView().speaking).toBe(false)
    expect(voice.speaking).toHaveBeenCalledWith(1, expect.objectContaining({ call, language: 'hu', voice: null }))
    expect(ends()).toEqual([expect.objectContaining({ text: 'Ez az első. Ez a második?', by: undefined })])
  })

  it.each([
    ['speech', () => say(phrase('stop', Date.now()))],
    ['click', (conversation: VoiceConversationType) => conversation.interrupt()],
    ['sent', (conversation: VoiceConversationType) => conversation.send()],
    ['off', (conversation: VoiceConversationType) => conversation.setSpeak(false)],
    ['left', (conversation: VoiceConversationType) => void conversation.close()],
  ] satisfies [string, (conversation: VoiceConversationType) => void][])('stops at once: %s', async (by, stopIt) => {
    const conversation = await start()
    const call = await ask()
    await write(call, 'One of the two. Then ')
    expect(texts()).toHaveLength(1)
    stopIt(conversation)
    expect(texts()).toEqual([])
    await finish(call, 'One of the two. Then the other.')
    await vi.advanceTimersByTimeAsync(1_000)
    expect(texts()).toEqual([])
    expect(ends()).toEqual([expect.objectContaining({ by, text: 'One of the two.' })])
    expect(conversation.getView().speaking).toBe(false)
  })

  it('leaves the answers to what was said on another page to that one', async () => {
    await start()
    await write(await ask('theirs'), 'One of the two. Then ')
    expect(texts()).toEqual([])
  })

  it('reads the session’s news though nothing was said, but not where the user talks on another page', async () => {
    await start()
    tell({ type: 'ready', now: at, talk_with: 'session' })
    const tells = async (text: string) => {
      const news = await event({ kind: 'session_news', state: 'done', text: 'Fixed.' })
      const through = theirs
      const call = await event({ kind: 'call_started', purpose: 'reply', through, news, provider: 'p', model: 'm', effort: null })
      await finish(call, text)
    }
    let theirs = 0
    await tells('The login is fixed.')
    expect(texts()).toEqual(['The login is fixed.'])
    await endSentence()
    theirs = await event({ kind: 'heard', key: 'theirs', text: 'Good.' })
    await tells('The other one too.')
    expect(texts()).toEqual([])
  })

  it('goes on reading when the answer passes a message on', async () => {
    await start()
    const call = await ask()
    await finish(call, 'I pass it on. Now the other.')
    await event({ kind: 'action_started', call, name: 'send_message', through: 1, text: 'Fix the login.' })
    await event({ kind: 'message_sent', action: id, text: 'Fix the login.', through: 1, queued: false })
    expect(texts()).toEqual(['I pass it on.'])
    await endSentence()
    expect(texts()).toEqual(['Now the other.'])
  })

  it('says it when there’s no voice for the language, and stays silent', async () => {
    const conversation = await start()
    window.speechSynthesis.getVoices = () => voices('en-US') as unknown as SpeechSynthesisVoice[]
    const call = await ask()
    await finish(call, 'Ez az első. Ez a második.')
    expect(texts()).toEqual([])
    expect(conversation.getView().speechProblem).toContain('no Hungarian voice')
    await finish(await ask(), 'This is the next.')
    expect(texts()).toEqual(['This is the next.'])
    expect(conversation.getView().speechProblem).toBeNull()
  })

  it('asks a provider for the next sentence while one plays, and says it when it can’t', async () => {
    prefer({ voices: { hu: null, en: { provider: 'tts', voice: 'amy' } } })
    voice.speak.mockImplementation(async (_: string, text: string) => new TextEncoder().encode(text.padEnd(60)).buffer)
    const conversation = await start()
    const call = await ask()
    await finish(call, 'This is one. That is two. And this is three.')
    expect(playing.map(({ text }) => text)).toEqual(['This is one.'])
    expect(voice.speak.mock.calls.map(([language, text]) => [language, text])).toEqual([['en', 'This is one.'], ['en', 'That is two.']])
    expect(saying).toEqual([])
    voice.speak.mockRejectedValue(new Error('unknown voice'))
    playing.shift()!.onended!()
    await settle()
    expect(playing.map(({ text }) => text)).toEqual(['That is two.'])
    playing.shift()!.onended!()
    await settle()
    expect(conversation.getView()).toMatchObject({ speechProblem: 'unknown voice' })
    expect(saying).toEqual([])
    expect(ends()).toEqual([expect.objectContaining({ by: 'failed', error: 'unknown voice', text: 'This is one. That is two.' })])
  })

  /** The microphone hears a sound, or the quiet, for so long. */
  const hears = async (level: number, ms: number) => {
    for (let at = 0; at < ms; at += 40) {
      line.onSound!(new Int16Array(640).fill(level * 32_767))
      await vi.advanceTimersByTimeAsync(40)
    }
  }
  const pauses = () => voice.speakingPaused.mock.calls.map(([, , pause]) => pause)
  /** Someone's voice until now, as a provider tells it: that it began, then its text. */
  const voiceOf = async (text: string, ms: number) => {
    const began = Date.now()
    say({ type: 'speech_started', at: began })
    await hears(0.2, ms)
    say({ type: 'speech_ended', at: Date.now() })
    await vi.advanceTimersByTimeAsync(500)
    say({ type: 'phrase', text, start: began, end: began + ms, took: 100, last: true })
    await settle()
  }
  const TEXT = 'Bring the images to the wiki as well. Then '

  it('pauses at a sound, and goes on when no words come', async () => {
    const conversation = await start()
    await write(await ask(), TEXT)
    voice.cancel.mockClear()
    await hears(0.001, 400)
    expect(texts()).toHaveLength(1)
    // A cough.
    await hears(0.2, 160)
    expect(texts()).toEqual([])
    expect(conversation.getView()).toMatchObject({ speaking: true, paused: true })
    await hears(0.001, 800)
    expect(texts()).toEqual([])
    await hears(0.001, 400)
    expect(texts()).toEqual(['Bring the images to the wiki as well.'])
    expect(conversation.getView()).toMatchObject({ speaking: true, paused: false })
    expect(pauses()).toEqual([expect.objectContaining({ number: 1, heard: '', by: undefined })])
    expect(ends()).toEqual([])
    expect(voice.cancel).not.toHaveBeenCalled()
  })

  it('leaves the answer once the words are the user’s, and nothing they said is lost', async () => {
    const conversation = await start()
    await write(await ask(), TEXT)
    voice.heard.mockClear()
    await hears(0.001, 1_200)
    await voiceOf('No.', 300)
    // One word is too little to tell.
    expect(conversation.getView()).toMatchObject({ speaking: true, paused: true })
    expect(voice.heard).not.toHaveBeenCalled()
    await voiceOf('Leave the images out.', 1_200)
    expect(ends()).toEqual([expect.objectContaining({ by: 'speech' })])
    expect(pauses()).toEqual([expect.objectContaining({ by: 'speech', heard: 'No. Leave the images out.' })])
    expect(conversation.getView().paused).toBe(false)
    const heard = voice.heard.mock.calls as unknown as [number, { text: string }][]
    expect(heard.map(([, { text }]) => text)).toEqual(['No.', 'Leave the images out.'])
    voice.turn.mockClear()
    await vi.advanceTimersByTimeAsync(1_100)
    expect(voice.turn).toHaveBeenCalledTimes(1)
  })

  it('never takes its own voice for the user’s, and stops pausing for it', async () => {
    const conversation = await start()
    await write(await ask(), TEXT)
    voice.heard.mockClear()
    voice.cancel.mockClear()
    for (let time = 0; time < 5; time++) {
      // Misheard at times.
      await voiceOf(time === 2 ? 'yeah the' : 'bring the', 300)
      await vi.advanceTimersByTimeAsync(1_200)
      expect(texts()).toEqual(['Bring the images to the wiki as well.'])
    }
    expect(pauses()).toHaveLength(3)
    expect(voice.heard).not.toHaveBeenCalled()
    expect(voice.cancel).not.toHaveBeenCalled()
    expect(ends()).toEqual([])
    // Words still interrupt it, without the ones of its own.
    await voiceOf('seven', 300)
    await voiceOf('to the wiki no forget about that', 2_500)
    expect(voice.heard).toHaveBeenCalledWith(1, expect.objectContaining({ text: 'no forget about that' }))
    expect(voice.heard).toHaveBeenCalledTimes(1)
    expect(ends()).toEqual([expect.objectContaining({ by: 'speech' })])
    expect(conversation.getView().paused).toBe(false)
  })

  it('pauses only for the user, where it knows their voice', async () => {
    const conversation = await start()
    say({ type: 'ready', one_voice: true })
    await write(await ask(), TEXT)
    voice.heard.mockClear()
    // A film.
    await hears(0.3, 2_000)
    say({ type: 'ignored', start: Date.now() - 2_000, end: Date.now(), score: 0.1 })
    expect(texts()).toEqual(['Bring the images to the wiki as well.'])
    expect(conversation.getView()).toMatchObject({ speaking: true, paused: false })
    expect(pauses()).toEqual([])
    // One word is enough, and so are the ones it says itself.
    await voiceOf('Bring', 300)
    expect(voice.heard).toHaveBeenCalledWith(1, expect.objectContaining({ text: 'Bring' }))
    expect(texts()).toEqual([])
    expect(ends()).toEqual([expect.objectContaining({ by: 'speech' })])
  })

  it('reads on when it’s to listen to everyone, and does so afterwards', async () => {
    const conversation = await start()
    say({ type: 'ready', one_voice: true })
    await finish(await ask(), 'This is one.')
    listen.mockClear()
    conversation.hearEveryone(true)
    // A film.
    await hears(0.3, 2_000)
    expect(texts()).toEqual(['This is one.'])
    expect(conversation.getView()).toMatchObject({ everyone: true, speaking: true, paused: false })
    expect(listen).not.toHaveBeenCalled()
    await endSentence()
    await vi.advanceTimersByTimeAsync(500)
    expect(conversation.getView().speaking).toBe(false)
    expect(line.url).toBe('api/voice/listen?everyone=true')
  })

  const notForMe = (call: number, phrases: number[]) =>
    event({ kind: 'call_finished', call, purpose: 'reply', text: '', served_by: { provider: 'p', model: 'm' }, usage: null, not_for_me: phrases })

  it('goes on with the answer that was cut off by what wasn’t for it', async () => {
    const conversation = await start()
    await finish(await ask(), 'This is one. That is two. And this is three.')
    await endSentence()
    expect(texts()).toEqual(['That is two.'])
    const call = await ask()
    expect(texts()).toEqual([])
    await notForMe(call, [call - 1])
    expect(texts()).toEqual(['That is two.'])
    expect(conversation.getView().state.heard).toHaveLength(1)
    await endSentence()
    await endSentence()
    await vi.advanceTimersByTimeAsync(500)
    expect(ends().at(-1)).toMatchObject({ by: undefined, text: 'This is one. That is two. And this is three.' })

    // The user says that it was for it.
    conversation.forMe(call)
    await settle()
    const [[, left, key]] = voice.forMe.mock.calls
    expect(left).toBe(call)
    const through = await event({ kind: 'for_me', call, key, text: 'hi' })
    const again = await event({ kind: 'call_started', purpose: 'reply', through, provider: 'p', model: 'm', effort: null })
    await finish(again, 'So that was for me.')
    expect(texts()).toEqual(['So that was for me.'])
  })

  it('stays silent after what wasn’t for it, once the user stopped it', async () => {
    const conversation = await start()
    await finish(await ask(), 'This is one. That is two.')
    conversation.interrupt()
    const call = await ask()
    await notForMe(call, [call - 1])
    expect(texts()).toEqual([])
  })

  it('expects a short answer once it asked something', async () => {
    await start()
    say({ type: 'ready', one_voice: true })
    const over = async (text: string) => {
      await finish(await ask(), text)
      await endSentence()
      await vi.advanceTimersByTimeAsync(500)
    }
    await over('That is done.')
    expect(expectAnswer).not.toHaveBeenCalled()
    await over('Also the pictures?')
    expect(expectAnswer).toHaveBeenCalledWith(15_000)
  })

  it('listens between its sentences, where it hears itself', async () => {
    const conversation = await start()
    await finish(await ask(), 'Bring the images to the wiki. Bring the notes to the wiki. Then look at them.')
    for (let time = 0; time < 3; time++) await voiceOf('bring the', 300)
    await hears(0.2, 500)
    await endSentence()
    await hears(0.001, 480)
    expect(texts()).toEqual([])
    await hears(0.001, 40)
    expect(texts()).toEqual(['Bring the notes to the wiki.'])
    await hears(0.2, 500)
    await endSentence()
    // This isn't its own voice.
    await hears(0.2, 600)
    expect(texts()).toEqual([])
    expect(conversation.getView().paused).toBe(true)
  })

  it('takes the last of its own voice, heard once it’s over, for nothing', async () => {
    await start()
    await finish(await ask(), 'Bring the images to the wiki as well.')
    voice.heard.mockClear()
    const from = Date.now()
    await vi.advanceTimersByTimeAsync(1_500)
    await endSentence()
    await vi.advanceTimersByTimeAsync(700)
    say({ type: 'phrase', text: 'bring images to the wiki as well', start: from + 100, end: Date.now() - 500, took: 100, last: true })
    await settle()
    expect(voice.heard).not.toHaveBeenCalled()
    // A short answer right after it is the user's.
    await voiceOf('Yes.', 300)
    expect(voice.heard).toHaveBeenCalledWith(1, expect.objectContaining({ text: 'Yes.' }))
  })

  it('goes on where it paused in a provider’s voice', async () => {
    prefer({ voices: { hu: null, en: { provider: 'tts', voice: 'amy' } } })
    voice.speak.mockImplementation(async (_: string, text: string) => new TextEncoder().encode(text.padEnd(60)).buffer)
    await start()
    await finish(await ask(), 'This is one. That is two.')
    clock = 2
    await hears(0.2, 160)
    expect(playing).toEqual([])
    await hears(0.001, 1_200)
    expect(playing).toMatchObject([{ text: 'This is one.', from: 1.7 }])
    playing.shift()!.onended!()
    await settle()
    expect(playing).toMatchObject([{ text: 'That is two.', from: 0 }])
  })

  describe('with the browser’s recognizer', () => {
    type Fake = Record<string, (event?: unknown) => void> & { start: ReturnType<typeof vi.fn> }
    const result = (text: string, isFinal: boolean) => ({ results: [{ 0: { transcript: text }, isFinal }] })
    /** Talks with it until it begins to answer; `take` is what its `start` does. */
    async function answered(take: (track?: unknown) => void) {
      const recognition = { start: vi.fn(take), stop: vi.fn(), abort: vi.fn() } as unknown as Fake
      Object.assign(window, { SpeechRecognition: function () { return recognition } })
      vi.stubGlobal('navigator', { userAgent: '' })
      vi.stubGlobal('document', Object.assign(new EventTarget(), { visibilityState: 'visible' }))
      const conversation = new VoiceConversation(1, { provider: 'p', model: 'm', effort: null })
      voice.recognizer.mockResolvedValue(null)
      conversation.open()
      conversation.setSpeak(true)
      conversation.listen('en')
      await settle()
      recognition.onstart()
      saying = []
      recognition.onresult(result('hi', true))
      await settle()
      const [, { key }] = voice.heard.mock.calls.at(-1) as unknown as [number, { key: string }]
      voice.heard.mockClear()
      await write(await ask(key), TEXT)
      expect(texts()).toHaveLength(1)
      recognition.onend()
      recognition.onstart()
      return { conversation, recognition }
    }

    it('tells by the words alone, where it takes no track', async () => {
      const { conversation, recognition } = await answered(() => {})
      expect(openMicrophone).not.toHaveBeenCalled()
      expect(conversation.getView()).toMatchObject({ speaking: true, canTalk: true })
      await vi.advanceTimersByTimeAsync(2_000)
      recognition.onresult(result('bring the images', false))
      expect(conversation.getView().interim).toBe('')
      expect(texts()).toHaveLength(1)
      recognition.onresult(result('bring the images no forget about that', false))
      expect(conversation.getView().interim).toBe('no forget about that')
      expect(texts()).toEqual([])
      recognition.onresult(result('bring the images no forget about that', true))
      await settle()
      expect(voice.heard).toHaveBeenCalledWith(1, expect.objectContaining({ text: 'no forget about that' }))
    })

    it('gives it the microphone without the page’s own voice, where it takes that', async () => {
      const track = {}
      const close = vi.fn()
      openMicrophone.mockResolvedValue({ track, close })
      const { conversation, recognition } = await answered((given) => {
        if (given !== undefined && given !== track) throw new TypeError()
      })
      expect(openMicrophone).toHaveBeenCalledTimes(1)
      expect(recognition.start).toHaveBeenLastCalledWith(track)
      const [onSound] = openMicrophone.mock.calls[0]
      for (let piece = 0; piece < 4; piece++) onSound(new Int16Array(640).fill(5_000))
      expect(conversation.getView().paused).toBe(true)
      expect(texts()).toEqual([])
      conversation.setSpeak(false)
      recognition.onend()
      await vi.advanceTimersByTimeAsync(300)
      expect(close).toHaveBeenCalledTimes(1)
      expect(recognition.start.mock.lastCall).toEqual([])
    })

    it('says that only a tap interrupts it, where it can’t listen while it speaks', async () => {
      const { conversation, recognition } = await answered(() => {})
      recognition.onerror({ error: 'audio-capture' })
      expect(conversation.getView()).toMatchObject({ canTalk: false, speaking: true, problem: null })
      recognition.start.mockClear()
      recognition.onend()
      conversation.interrupt()
      expect(texts()).toEqual([])
      await vi.advanceTimersByTimeAsync(500)
      expect(recognition.start).toHaveBeenCalledTimes(1)
      recognition.onstart()
      expect(conversation.getView()).toMatchObject({ canTalk: true, listening: true, speaking: false })
      // From then on it stops listening before it speaks.
      recognition.onresult(result('go on', true))
      await settle()
      const [, { key }] = voice.heard.mock.calls.at(-1) as unknown as [number, { key: string }]
      await write(await ask(key), TEXT)
      expect(texts()).toEqual([])
      expect(conversation.getView()).toMatchObject({ canTalk: false, speaking: true })
      recognition.onend()
      await settle()
      expect(texts()).toHaveLength(1)
    })
  })
})
