import { expect, it } from 'vitest'
import type { VoiceEvent, VoiceTopic } from '../api'
import { addEvent, agendaLabel, EMPTY, hasNews, isDue } from './state'

const at = '2026-01-01T10:00:00.000Z'
const after = (events: VoiceEvent[]) => events.reduce(addEvent, EMPTY)
const served_by = { provider: 'fake', model: 'tiny' }
const call = (id: number, purpose: 'reply' | 'draft'): VoiceEvent => ({
  id, at, kind: 'call_started', purpose, through: 1, provider: 'fake', model: 'tiny', effort: 'low',
})
const told: VoiceEvent[] = [
  { id: 1, at, kind: 'heard', key: 'k', text: 'Send it', language: 'en' },
  call(2, 'reply'),
  call(3, 'draft'),
  { id: 4, at, kind: 'call_finished', call: 2, purpose: 'reply', text: '', tool: 'send_draft', served_by, usage: null },
  { id: 5, at, kind: 'action_started', call: 2, name: 'send_draft', through: 1 },
]
const ready: VoiceEvent[] = [
  { id: 6, at, kind: 'call_finished', call: 3, purpose: 'draft', text: 'Do it', served_by, usage: null },
  { id: 7, at, kind: 'action_counting', action: 5, ms: 3_000 },
]

it('counts down once the draft is ready', () => {
  expect(after(told).action).toEqual({ id: 5, sendsAt: null })
  const counting = after([...told, ...ready])
  expect(counting.action).toEqual({ id: 5, sendsAt: Date.parse(at) + 3_000 })
  expect(isDue(counting)).toBe(false)
  const sent = addEvent(counting, { id: 8, at, kind: 'sent', text: 'Do it', through: 1, action: 5 })
  expect(sent).toMatchObject({ action: null, heard: [], draft: { text: '' } })
})

it('keeps the draft when it’s stopped, and says why it failed until the user goes on', () => {
  const events = [...told, ...ready]
  const stopped = after([...events, { id: 8, at, kind: 'action_cancelled', action: 5, by: 'user' }])
  expect(stopped).toMatchObject({ action: null, unsentError: null, draft: { text: 'Do it' } })
  const failed = after([...events, { id: 8, at, kind: 'action_failed', action: 5, error: 'the queue is full' }])
  expect(failed).toMatchObject({ action: null, unsentError: 'the queue is full', draft: { text: 'Do it' } })
  expect(addEvent(failed, { id: 9, at, kind: 'heard', key: 'l', text: 'Hm', language: 'en' }).unsentError).toBe(null)
})

it('keeps the last answer when the model only sends', () => {
  const answered: VoiceEvent = { id: 4, at, kind: 'call_finished', call: 2, purpose: 'reply', text: 'Ready.', served_by, usage: null }
  const again: VoiceEvent = { id: 11, at, kind: 'call_finished', call: 10, purpose: 'reply', text: '', tool: 'send_draft', served_by, usage: null }
  expect(after([...told.slice(0, 3), answered, call(10, 'reply'), again]).reply.text).toBe('Ready.')
})

it('keeps the draft when a rewrite finds nothing to write', () => {
  const again: VoiceEvent = { id: 9, at, kind: 'call_finished', call: 8, purpose: 'draft', text: '', served_by, usage: null }
  expect(after([...told, ...ready, call(8, 'draft'), again]).draft).toEqual({ id: 9, text: 'Do it', through: 1 })
})

it('follows the agenda from answer to answer, and after sending', () => {
  const images = { state: 'done', text: 'images, upload' } as const
  const originals = { state: 'now', text: 'the originals' } as const
  const answered = (id: number, agenda?: VoiceTopic[]): VoiceEvent => ({
    id, at, kind: 'call_finished', call: id - 1, purpose: 'reply', text: 'Hm.', served_by, usage: null, agenda,
  })
  const events = [told[0], call(2, 'reply'), answered(3, [images, originals]), call(4, 'reply'), answered(5)]
  const state = after(events)
  expect(state.agenda).toEqual([images, originals])
  expect(agendaLabel(state.agenda)).toEqual({ topic: 'The originals', place: '2 of 2' })
  expect(agendaLabel([images, { ...originals, state: 'next' }])).toEqual({ topic: 'Topics', place: '1 of 2 done' })
  const sent = { id: 6, at, kind: 'sent', text: 'Do it', through: 1 } as const
  expect(addEvent(state, { ...sent, agenda: [originals] }).agenda).toEqual([originals])
  expect(addEvent(state, sent).agenda).toEqual([])
})

it('leaves no trace of what wasn’t for it, until the user says it was', () => {
  const ended = (id: number, call: number, purpose: 'reply' | 'draft', text: string, not_for_me?: number[]): VoiceEvent => ({
    id, at, kind: 'call_finished', call, purpose, text, served_by, usage: null, not_for_me,
  })
  const events: VoiceEvent[] = [
    told[0], call(2, 'reply'), call(3, 'draft'), ended(4, 2, 'reply', 'Good.'), ended(5, 3, 'draft', 'Do it'),
    { id: 6, at, kind: 'heard', key: 'l', text: 'Dinner?', language: 'en' },
    { ...call(7, 'reply'), through: 6 } as VoiceEvent, { ...call(8, 'draft'), through: 6 } as VoiceEvent,
    ended(9, 8, 'draft', 'Do it, and dinner'), ended(10, 7, 'reply', '', [6]),
  ]
  const state = after(events)
  expect(state).toMatchObject({ draft: { id: 5, text: 'Do it', through: 1 }, reply: { text: 'Good.' }, calls: {} })
  expect(state.heard.map(({ id }) => id)).toEqual([1])
  expect(isDue(state)).toBe(false)
  const back = addEvent(state, { id: 11, at, kind: 'for_me', call: 7, key: 'm', text: 'Dinner?' })
  expect(back.heard.map(({ text }) => text)).toEqual(['Send it', 'Dinner?'])
  expect(isDue(back)).toBe(true)
})

it('holds a message for the session while the user talks on, and has nothing left once it’s sent', () => {
  const started: VoiceEvent = { id: 5, at, kind: 'action_started', call: 2, name: 'send_message', through: 1, text: 'Fix it.' }
  const counting: VoiceEvent = { id: 6, at, kind: 'action_counting', action: 5, ms: 3_000 }
  const events = [told[0], started, counting]
  expect(after(events).action).toEqual({ id: 5, sendsAt: Date.parse(at) + 3_000, message: true })
  const held = after([...events, { id: 7, at, kind: 'action_held', action: 5 }])
  expect(held.action).toEqual({ id: 5, sendsAt: null, message: true, held: true })
  expect(addEvent(held, { ...counting, id: 8 }).action).not.toHaveProperty('held')
  const sent = addEvent(held, { id: 9, at, kind: 'message_sent', action: 5, text: 'Fix it.', through: 1, queued: false })
  expect(sent.action).toBe(null)
  // Its card says why.
  expect(addEvent(held, { id: 9, at, kind: 'action_failed', action: 5, error: 'full' })).toMatchObject({ action: null, unsentError: null })
})

it('has the session’s news until an answer told them', () => {
  const news = (id: number, state: 'done' | 'approval' | 'over'): VoiceEvent => ({ id, at, kind: 'session_news', state })
  const telling: VoiceEvent = { ...call(3, 'reply'), news: 2 } as VoiceEvent
  const events = [told[0], news(2, 'done')]
  expect(hasNews(after(events), 0)).toBe(true)
  expect(hasNews(after(events), 2)).toBe(false)
  expect(hasNews(after([...events, telling]), 0)).toBe(false)
  const answered: VoiceEvent = { id: 5, at, kind: 'call_finished', call: 3, purpose: 'reply', text: 'Done.', served_by, usage: null }
  expect(hasNews(after([...events, telling, answered]), 0)).toBe(false)
  // What came meanwhile is still to be told.
  expect(hasNews(after([...events, telling, news(4, 'done'), answered]), 0)).toBe(true)
  // Failed, it waits for the user or for more of them.
  const failed: VoiceEvent = { id: 5, at, kind: 'call_failed', call: 3, purpose: 'reply', text: '', error: 'overloaded' }
  expect(hasNews(after([...events, telling, failed]), 0)).toBe(false)
  expect(hasNews(after([...events, telling, failed, news(6, 'done')]), 0)).toBe(true)
  // The approval was given in the chat.
  expect(hasNews(after([told[0], news(2, 'approval'), news(3, 'over')]), 0)).toBe(false)
})
