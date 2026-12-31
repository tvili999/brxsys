import { describe, expect, it } from 'vitest'
import type { VoiceEvent, VoiceTiming } from '../api'
import { hearInterim } from './hearing'
import { axisOf, clock, entriesOf, liveEntries, marksOf, roughly, startOf, withIgnored, xOf, type Bar } from './log'

const T = Date.parse('2026-01-01T10:00:00.000Z')
const at = (ms: number) => new Date(T + ms).toISOString()
const timing = (changes: Partial<VoiceTiming> = {}): VoiceTiming => ({
  waited: 0,
  speech_start: null,
  speech_end: null,
  interims: [],
  left_out: 0,
  ...changes,
})
const heard = (id: number, ms: number, text: string, timing?: VoiceTiming): VoiceEvent => ({
  id, at: at(ms), kind: 'heard', key: `k${id}`, text, language: 'en', timing,
})
const started = (id: number, ms: number, purpose: 'reply' | 'draft' = 'reply'): VoiceEvent => ({
  id, at: at(ms), kind: 'call_started', purpose, through: 1, provider: 'fake', model: 'tiny', effort: 'low',
})
const first = (id: number, ms: number, call: number): VoiceEvent => ({ id, at: at(ms), kind: 'first_text', call, purpose: 'reply' })
const cancelled = (id: number, ms: number, call: number): VoiceEvent => ({
  id, at: at(ms), kind: 'call_cancelled', call, purpose: 'reply', text: 'half',
})
const failed = (id: number, ms: number, call: number): VoiceEvent => ({
  id, at: at(ms), kind: 'call_failed', call, purpose: 'reply', text: '', error: 'overloaded',
})

describe('entries', () => {
  it('times a phrase by what the recognizer told', () => {
    const [entry] = entriesOf([
      heard(1, 5_000, 'hi', timing({ waited: 1_000, speech_start: 3_200, speech_end: 500, interims: [{ before: 2_000, text: 'h' }] })),
    ])
    expect(entry).toMatchObject({ label: 'Phrase 1', at: T + 4_000, timing: '2.7 s of voice, text after 0.5 s', text: 'hi' })
    expect(entry.bars).toEqual([
      { lane: 'voice', look: 'voice', from: T + 800, to: T + 3_500 },
      { lane: 'text', look: 'text', from: T + 2_000, to: T + 4_000, waiting: { from: T + 3_500, to: T + 4_000 } },
    ])
  })

  it('shows how long recognizing a phrase took', () => {
    const [entry] = entriesOf([heard(1, 5_000, 'hi', timing({ speech_start: 3_000, speech_end: 1_200, took: 541 }))])
    expect(entry.timing).toBe('1.8 s of voice, text after 1.2 s, recognized in 541 ms')
    expect(entry.bars).toEqual([
      { lane: 'voice', look: 'voice', from: T + 2_000, to: T + 3_800 },
      { lane: 'text', look: 'text', from: T + 3_800, to: T + 5_000, waiting: { from: T + 3_800, to: T + 4_459 } },
    ])
  })

  it('says it when only the texts have a time, or nothing has', () => {
    const [byText, without] = entriesOf([
      heard(1, 5_000, 'hi', timing({ interims: [{ before: 2_000, text: 'h' }, { before: 300, text: 'hi' }] })),
      heard(2, 6_000, 'old'),
    ])
    expect(byText.timing).toBe('2.0 s from first to final text')
    expect(byText.bars[0]).toEqual({ lane: 'voice', look: 'about', from: T + 3_000, to: T + 4_700 })
    expect(without.timing).toBe('')
    expect(without.bars.map(({ lane }) => lane)).toEqual(['text'])
  })

  it('follows a call to its end, in one entry', () => {
    const events = [heard(1, 0, 'a'), heard(2, 500, 'b'), { id: 3, at: at(1_600), kind: 'turn_ended' } as VoiceEvent, started(4, 1_600)]
    expect(entriesOf(events).at(-1)).toMatchObject({ status: 'running', timing: 'waiting for text', bars: [{ to: null }] })
    events.push(first(5, 2_400, 4))
    expect(entriesOf(events).at(-1)).toMatchObject({ status: 'running', timing: 'first text after 0.8 s' })
    events.push(cancelled(6, 2_700, 4))
    const entries = entriesOf(events)
    expect(entries).toHaveLength(4)
    expect(entries[2]).toMatchObject({ timing: '1.1 s after the last text', text: 'Phrases 1 and 2 go to the model' })
    expect(entries[3]).toMatchObject({
      status: 'cancelled',
      timing: 'first text after 0.8 s, cancelled after 1.1 s',
      text: 'half',
      bars: [{ look: 'cancelled', waiting: { from: T + 1_600, to: T + 2_400 } }],
    })
  })

  it('tells of a branch of the session, and what came from the cache', () => {
    const branch = { ...started(1, 0), branch: true } as VoiceEvent
    expect(entriesOf([branch])[0].timing).toBe('in a branch, low effort, waiting for text')
    const usage = { input: 4, output: 20, cache_read: 37_215, cache_write: 616 }
    const end: VoiceEvent = {
      id: 3, at: at(2_000), kind: 'call_finished', call: 1, purpose: 'reply', text: 'a', served_by: { provider: 'p', model: 'm' }, usage,
    }
    expect(entriesOf([branch, first(2, 900, 1), end])[0].timing).toBe(
      'in a branch, low effort, first text after 0.9 s, done after 2.0 s, 37215 tokens from the cache',
    )
    expect(entriesOf([started(1, 0), end])[0].timing).toBe('done after 2.0 s')
  })

  it('follows an action to its end, in one entry', () => {
    const events: VoiceEvent[] = [
      started(1, 0),
      { id: 2, at: at(1_000), kind: 'action_started', call: 1, name: 'send_draft', through: 1 },
    ]
    expect(entriesOf(events)[1]).toMatchObject({ status: 'running', timing: 'send_draft', text: 'Waits for the draft', bars: [{ to: null }] })
    events.push({ id: 3, at: at(1_500), kind: 'action_counting', action: 2, ms: 3_000 })
    expect(entriesOf(events)[1]).toMatchObject({ status: 'running', text: 'Sends in 3.0 s, unless it’s cancelled' })
    const ended = (event: VoiceEvent) => entriesOf([...events, event])
    const sent = ended({ id: 4, at: at(4_500), kind: 'sent', text: 'a', through: 1, action: 2 })
    expect(sent.map(({ kind, status }) => [kind, status])).toEqual([['reply', 'running'], ['action', 'done'], ['send', 'done']])
    expect(sent[1].bars).toEqual([
      { lane: 'actions', look: 'action', from: T + 1_000, to: T + 4_500, waiting: { from: T + 1_000, to: T + 1_500 } },
    ])
    expect(ended({ id: 4, at: at(2_000), kind: 'action_cancelled', action: 2, by: 'speech' })[1]).toMatchObject({
      status: 'cancelled',
      text: 'Cancelled, as the user talked on',
    })
    expect(ended({ id: 4, at: at(2_000), kind: 'action_failed', action: 2, error: 'full' })[1]).toMatchObject({
      status: 'failed',
      text: 'Nothing sent: full',
    })
    const restarted = ended({ id: 4, at: at(9_000_000), kind: 'action_cancelled', action: 2, by: 'restart' })
    expect(restarted[1].bars[0].to).toBe(T + 1_500)
  })

  it('follows an answer that’s read aloud, and what cut it off', () => {
    const speaking = (id: number, ms: number): VoiceEvent => ({
      id, at: at(ms), kind: 'speaking_started', call: 1, language: 'hu', voice: { provider: 'tts', voice: 'anna' }, waited: 100,
    })
    const events: VoiceEvent[] = [started(1, 0), speaking(2, 1_100)]
    expect(entriesOf(events)[1]).toMatchObject({ status: 'running', text: 'Hungarian, anna of tts', bars: [{ from: T + 1_000, to: null }] })
    const ended = (end: object) =>
      entriesOf([...events, { id: 3, at: at(3_000), kind: 'speaking_ended', speaking: 2, text: 'Szia.', waited: 0, ...end }])[1]
    expect(ended({})).toMatchObject({ status: 'done', timing: '2.0 s', text: 'Szia.', bars: [{ lane: 'spoken', look: 'call', to: T + 3_000 }] })
    expect(ended({ by: 'speech' })).toMatchObject({ status: 'cancelled', timing: '2.0 s, cut off, as the user talked' })
    expect(ended({ by: 'failed', error: 'gone' })).toMatchObject({ status: 'failed', text: 'gone: Szia.' })
    const paused = (end: object) =>
      entriesOf([...events, { id: 3, at: at(2_600), kind: 'speaking_paused', speaking: 2, number: 1, ms: 1_000, heard: '', waited: 100, ...end }])[2]
    expect(paused({})).toMatchObject({
      label: 'Pause', at: T + 1_500, timing: '1.0 s, then it went on', text: 'No words were heard',
      bars: [{ lane: 'spoken', look: 'pause', from: T + 1_500, to: T + 2_500 }],
    })
    expect(paused({ by: 'speech', heard: 'not that' })).toMatchObject({ timing: '1.0 s, the user interrupted', text: 'Heard: not that' })
    // Its page was gone before it could tell the end.
    const [, lost, next] = entriesOf([...events, speaking(3, 9_100)])
    expect(lost).toMatchObject({ status: 'cancelled', bars: [{ to: T + 1_000 }] })
    expect(next).toMatchObject({ status: 'running' })
  })

  it('doesn’t take a call that a restart cut off for a long one', () => {
    const [entry] = entriesOf([started(1, 0), first(2, 900, 1), failed(3, 3_600_000, 1)])
    expect(entry).toMatchObject({ status: 'failed', timing: 'first text after 0.9 s', text: 'overloaded' })
    expect(entry.bars[0].to).toBe(T + 900)
  })

  it('tells what became of a message for the session, and the session’s news', () => {
    const events: VoiceEvent[] = [
      { id: 1, at: at(0), kind: 'action_started', call: 0, name: 'send_message', through: 1, text: 'Fix it.' },
      { id: 2, at: at(10), kind: 'action_counting', action: 1, ms: 3_000 },
      { id: 3, at: at(1_000), kind: 'action_held', action: 1 },
    ]
    expect(entriesOf(events)[0]).toMatchObject({ status: 'running', text: 'Waits for the next answer, as the user talked on' })
    const [message, news] = entriesOf([
      ...events,
      { id: 4, at: at(4_000), kind: 'action_counting', action: 1, ms: 3_000 },
      { id: 5, at: at(7_000), kind: 'message_sent', action: 1, text: 'Fix it.', through: 1, queued: true },
      { id: 6, at: at(9_000), kind: 'session_news', state: 'failed', text: 'I tried.', error: 'overloaded' },
    ])
    expect(message).toMatchObject({ status: 'done', text: 'In the session’s queue: Fix it.' })
    expect(news).toMatchObject({ label: 'News', timing: 'the session’s work failed', text: 'overloaded: I tried.' })
  })

  it('adds what isn’t stored yet, and a phrase only once', () => {
    const stored = entriesOf([heard(1, 0, 'a')])
    const hearing = hearInterim(null, 'c', T + 2_000)
    const phrase = (key: string) => ({ key, text: 'b', language: 'en' as const, hearing: { ...hearing, key }, at: T + 1_000 })
    const live = liveEntries(stored, [phrase('k1'), phrase('k2')], hearing, 50)
    expect(live.map(({ id, label, status }) => [id, label, status])).toEqual([
      ['phrase-k2', 'Phrase 2', 'done'],
      [`phrase-${hearing.key}`, 'Phrase 3', 'running'],
    ])
    expect(live[0].at).toBe(T + 1_050)
    expect(live[1].bars.map(({ from, to }) => [from, to])).toEqual([[T + 2_050, null], [T + 2_050, null]])
  })

  it('has the voices that were ignored among them, with how much they were like the user’s', () => {
    const stored = entriesOf([
      heard(1, 1_000, 'a'),
      started(2, 5_000),
      { id: 3, at: at(6_000), kind: 'call_finished', call: 2, purpose: 'reply', text: '', served_by: { provider: 'p', model: 'm' }, usage: null, not_for_me: [1] },
      { id: 4, at: at(9_000), kind: 'for_me', call: 2, key: 'k', text: 'a' },
    ])
    expect(stored.map(({ text }) => text)).toEqual(['a', '[not for me]', 'a'])
    const ignored = [{ start: T + 2_000, end: T + 4_000, score: 0.123 }, { start: T + 10_000, end: T + 11_000, score: null }]
    const all = withIgnored(stored, ignored, 50)
    expect(all.map(({ label }) => label)).toEqual(['Phrase 1', 'Ignored', 'Reply', 'Phrase 2', 'Ignored'])
    expect(all[1]).toMatchObject({ timing: '2.0 s', text: 'Another voice, 12% like yours', bars: [{ lane: 'voice', from: T + 2_050, to: T + 4_050 }] })
    expect(all[4].text).toBe('Another voice, not compared with yours')
  })
})

describe('the axis', () => {
  const bar = (from: number, to: number | null): Bar => ({ lane: 'reply', look: 'call', from: T + from, to: to === null ? null : T + to })

  it('is in proportion, but for long quiet times', () => {
    const axis = axisOf([bar(90_000_000, 90_001_000), bar(0, 1_000), bar(4_000, 5_000)], T)
    expect(axis.segments).toHaveLength(2)
    expect(xOf(axis, T + 2_000)).toBeCloseTo(2 * xOf(axis, T + 1_000))
    expect(xOf(axis, T + 90_000_000)).toBeLessThan(600)
    const { ticks, cuts } = marksOf(axis, T, 0, 10_000)
    expect(ticks.map(({ time }) => time)).toEqual([0, 2_000, 4_000, 90_000_000])
    expect(cuts.map(({ quiet }) => roughly(quiet))).toEqual(['1 day'])
    expect(marksOf(axis, T, 5_000, 6_000)).toEqual({ ticks: [], cuts: [] })
  })

  it('grows with what goes on', () => {
    const width = (now: number) => axisOf([bar(0, null)], T + now).width
    expect(width(3_000)).toBeGreaterThan(width(2_000))
    expect(width(-500)).toBe(width(0))
  })

  it('is empty without anything', () => {
    expect(axisOf([], T)).toEqual({ segments: [], width: 0 })
    expect(xOf(axisOf([], T), T)).toBe(0)
    expect(startOf([])).toBe(0)
  })
})

it('writes times', () => {
  expect(clock(43_650, true)).toBe('0:43.6')
  expect(clock(3_723_000)).toBe('1:02:03')
  expect(roughly(12_300)).toBe('12 s')
})
