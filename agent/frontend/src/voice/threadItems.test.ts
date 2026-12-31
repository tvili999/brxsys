import { expect, it } from 'vitest'
import type { VoiceEvent } from '../api'
import { threadOf } from './threadItems'

const at = '2026-01-01T10:00:00.000Z'
const served_by = { provider: 'fake', model: 'tiny' }
const heard = (id: number, text: string): VoiceEvent => ({ id, at, kind: 'heard', key: `k${id}`, text })
const answered = (id: number, call: number, text: string): VoiceEvent => ({
  id, at, kind: 'call_finished', call, purpose: 'reply', text, served_by, usage: null,
})
const cancelled = (id: number, call: number, text: string): VoiceEvent => ({
  id, at, kind: 'call_cancelled', call, purpose: 'reply', text,
})

it('is what was said and answered, across the drafts that were sent', () => {
  const events: VoiceEvent[] = [
    heard(1, 'Import my notes.'),
    heard(2, 'All of them.'),
    { id: 5, at, kind: 'call_finished', call: 4, purpose: 'draft', text: 'Import all notes', served_by, usage: null },
    answered(6, 3, 'Good. Also the pictures?'),
    { id: 7, at, kind: 'sent', text: 'Import all notes', through: 2 },
    heard(8, 'Yes.'),
  ]
  expect(threadOf(events)).toEqual([
    { id: 1, kind: 'said', text: 'Import my notes. All of them.' },
    { id: 3, kind: 'answer', text: 'Good. Also the pictures?' },
    { id: 7, kind: 'sent' },
    { id: 8, kind: 'said', text: 'Yes.' },
  ])
})

it('has a cut off answer only as far as it got', () => {
  expect(threadOf([heard(1, 'One'), cancelled(4, 2, ' '), heard(5, 'two'), cancelled(8, 6, 'So'), heard(9, 'three')])).toEqual([
    { id: 1, kind: 'said', text: 'One two' },
    { id: 6, kind: 'answer', text: 'So' },
    { id: 9, kind: 'said', text: 'three' },
  ])
})

it('puts an answer where it began, and leaves out one that only sends the draft', () => {
  expect(threadOf([heard(1, 'One'), heard(3, 'two'), answered(4, 2, 'Hm.'), answered(6, 5, '')])).toEqual([
    { id: 1, kind: 'said', text: 'One' },
    { id: 2, kind: 'answer', text: 'Hm.' },
    { id: 3, kind: 'said', text: 'two' },
  ])
})

it('has what was said to somebody else, until the user says it wasn’t', () => {
  const none: VoiceEvent = {
    id: 6, at, kind: 'call_finished', call: 5, purpose: 'reply', text: '', served_by, usage: null, not_for_me: [3, 4],
  }
  const events = [heard(1, 'One'), answered(2.5, 2, 'Hm.'), heard(3, 'dinner is'), heard(4, 'ready'), none, heard(7, 'two')]
  expect(threadOf(events)).toEqual([
    { id: 1, kind: 'said', text: 'One' },
    { id: 2, kind: 'answer', text: 'Hm.' },
    { id: 3, kind: 'ignored', call: 5, text: 'dinner is ready' },
    { id: 7, kind: 'said', text: 'two' },
  ])
  const restored: VoiceEvent = { id: 8, at, kind: 'for_me', call: 5, key: 'k8', text: 'dinner is ready' }
  expect(threadOf([...events, restored]).slice(2)).toEqual([{ id: 7, kind: 'said', text: 'two dinner is ready' }])
  // Again not for it.
  const again: VoiceEvent = { ...none, id: 10, call: 9, not_for_me: [8] }
  expect(threadOf([...events, restored, again]).at(-1)).toEqual({ id: 8, kind: 'ignored', call: 9, text: 'dinner is ready' })
})

it('has the messages for the session with what became of them, but none that an answer changed', () => {
  const passed = (id: number, text: string): VoiceEvent => ({
    id, at, kind: 'action_started', call: id - 1, name: 'send_message', through: 1, text,
  })
  const events: VoiceEvent[] = [
    heard(1, 'Fix it.'), passed(3, 'Fix it.'), { id: 4, at, kind: 'action_cancelled', action: 3, by: 'answer' },
    passed(6, 'Fix both.'), { id: 7, at, kind: 'message_sent', action: 6, text: 'Fix both.', through: 1, queued: false },
    passed(9, 'And this.'), { id: 10, at, kind: 'message_sent', action: 9, text: 'And this.', through: 1, queued: true },
    passed(12, 'Not that.'), { id: 13, at, kind: 'action_cancelled', action: 12, by: 'user' },
    passed(15, 'Nor that.'), { id: 16, at, kind: 'action_failed', action: 15, error: 'full' },
    passed(18, 'Now this.'),
  ]
  expect(threadOf(events).slice(1)).toEqual([
    { id: 6, kind: 'message', text: 'Fix both.', passed: 'sent' },
    { id: 9, kind: 'message', text: 'And this.', passed: 'queued' },
    { id: 12, kind: 'message', text: 'Not that.', passed: 'stopped' },
    { id: 15, kind: 'message', text: 'Nor that.', passed: 'failed', error: 'full' },
    { id: 18, kind: 'message', text: 'Now this.', passed: 'waiting' },
  ])
})
