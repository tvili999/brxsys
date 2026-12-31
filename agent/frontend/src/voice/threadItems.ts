import type { VoiceEvent } from '../api'

/** How far a message for the session got. */
export type Passed = 'waiting' | 'sent' | 'queued' | 'stopped' | 'left' | 'failed'

/** A part of the conversation as it's read: what the user said in one go, an answer, a message for the
 * session, or where a draft was sent. Its `id` is that of the event it began with. */
export type ThreadItem =
  | { id: number; kind: 'said'; text: string }
  | { id: number; kind: 'answer'; text: string }
  | { id: number; kind: 'sent' }
  | { id: number; kind: 'message'; text: string; passed: Passed; error?: string }
  /** What the user said to somebody else, as the call found. */
  | { id: number; kind: 'ignored'; call: number; text: string }

/** Where an event belongs: an answer where it began, as the user saw it. */
const placeOf = (event: VoiceEvent) => ('call' in event && event.kind !== 'for_me' ? event.call : event.id)

/** The conversation that the events tell of, oldest first. Phrases in a row are one. An answer that was
 * cut off is there as far as it got, and not at all when it didn't say anything. What wasn't for the panel
 * is only there where the user said it was, once they did. A message isn't there any more once an answer
 * changed or withdrew it. */
export function threadOf(events: readonly VoiceEvent[]): ThreadItem[] {
  const items: ThreadItem[] = []
  const restored = new Set(events.flatMap((event) => (event.kind === 'for_me' ? [event.call] : [])))
  /** The call that left a phrase out. */
  const leftOut = new Map<number, number>()
  for (const event of events) {
    if (event.kind === 'call_finished') for (const phrase of event.not_for_me ?? []) leftOut.set(phrase, event.call)
  }
  const passed = new Map<number, { passed: Passed | null; error?: string }>()
  for (const event of events) {
    if (event.kind === 'message_sent') passed.set(event.action, { passed: event.queued ? 'queued' : 'sent' })
    if (event.kind === 'action_failed') passed.set(event.action, { passed: 'failed', error: event.error })
    if (event.kind === 'action_cancelled') {
      passed.set(event.action, { passed: event.by === 'answer' ? null : event.by === 'user' ? 'stopped' : 'left' })
    }
  }
  for (const event of [...events].sort((a, b) => placeOf(a) - placeOf(b))) {
    switch (event.kind) {
      case 'heard':
      case 'for_me': {
        const last = items.at(-1)
        const call = leftOut.get(event.id)
        if (call !== undefined) {
          if (restored.has(call)) break
          if (last?.kind === 'ignored' && last.call === call) items[items.length - 1] = { ...last, text: `${last.text} ${event.text}` }
          else items.push({ id: event.id, kind: 'ignored', call, text: event.text })
          break
        }
        if (last?.kind === 'said') items[items.length - 1] = { ...last, text: `${last.text} ${event.text}` }
        else items.push({ id: event.id, kind: 'said', text: event.text })
        break
      }
      case 'call_finished':
      case 'call_cancelled':
        if (event.purpose === 'reply' && event.text.trim())
          items.push({ id: event.call, kind: 'answer', text: event.text })
        break
      case 'action_started': {
        if (event.name !== 'send_message') break
        const { passed: how, error } = passed.get(event.id) ?? { passed: 'waiting' }
        if (how) items.push({ id: event.id, kind: 'message', text: event.text, passed: how, ...(error && { error }) })
        break
      }
      case 'sent':
        items.push({ id: event.id, kind: 'sent' })
    }
  }
  return items
}
