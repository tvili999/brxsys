import { expect, it } from 'vitest'
import type { VoiceEvent } from '../api'
import { addEvent, EMPTY, isDue } from './state'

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
