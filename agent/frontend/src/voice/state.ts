import type { VoiceEvent, VoicePurpose, VoiceTopic } from '../api'

/** A call that runs: its text so far, the last phrase it read (by its event), and the last of the session's
 * news that it tells. */
type Running = { id: number; text: string; through: number; news?: number }

/** The draft, the event that set it (null when there's none), and the last phrase it has. */
type Draft = { id: number | null; text: string; through: number; byHand?: boolean }

/** What the voice panel shows of a conversation since the last draft was sent, made from its events
 * alone (see the backend's `voice.rs`). */
export type VoiceState = {
  /** The last event it has. */
  last: number
  heard: { id: number; key: string; text: string }[]
  draft: Draft
  /** The ones before it, the newest last: one that was written from words that weren't for the panel is
   * undone. */
  drafts: readonly Draft[]
  reply: { text: string; through: number }
  /** What there is to talk about, as the last answer left it. */
  agenda: VoiceTopic[]
  calls: Partial<Record<VoicePurpose, Running>>
  /** Why the last call for each purpose failed, until the next one starts. */
  errors: Partial<Record<VoicePurpose, { message: string; through: number; news?: number }>>
  /** What the session did that no answer told yet. */
  news: readonly { id: number; approval: boolean }[]
  /** The draft is about to be sent, as the user said, or a `message` for the session (by its
   * `action_started`): when, by the clock of the events, or null while it waits for the draft, or is `held` as
   * the user talks on. */
  action: { id: number; sendsAt: number | null; message?: true; held?: true } | null
  /** Why the last one sent nothing, until the user goes on. */
  unsentError: string | null
}

export const EMPTY: VoiceState = {
  last: 0,
  heard: [],
  draft: { id: null, text: '', through: 0 },
  drafts: [],
  reply: { text: '', through: 0 },
  agenda: [],
  calls: {},
  errors: {},
  news: [],
  action: null,
  unsentError: null,
}

function without<T extends object>(from: T, key: keyof T): T {
  const rest = { ...from }
  delete rest[key]
  return rest
}

export function addEvent(state: VoiceState, event: VoiceEvent): VoiceState {
  if (event.id <= state.last) return state
  const next = { ...state, last: event.id }
  switch (event.kind) {
    case 'heard':
      return {
        ...next,
        heard: [...state.heard, { id: event.id, key: event.key, text: event.text }],
        unsentError: null,
      }
    case 'for_me':
      return {
        ...next,
        heard: [...state.heard, { id: event.id, key: event.key, text: event.text }],
        unsentError: null,
      }
    case 'call_started':
      return {
        ...next,
        calls: {
          ...state.calls,
          [event.purpose]: { id: event.id, text: '', through: event.through, ...(event.news && { news: event.news }) },
        },
        errors: without(state.errors, event.purpose),
        unsentError: null,
      }
    case 'call_finished': {
      const { purpose, text } = event
      if (event.not_for_me?.length) return leaveOut({ ...next, calls: without(state.calls, purpose) }, event.not_for_me)
      const through = state.calls[purpose]?.through ?? 0
      const told = state.calls[purpose]?.news ?? 0
      const calls = without(state.calls, purpose)
      return purpose === 'draft'
        ? // One that found nothing to write leaves the draft.
          {
            ...next,
            calls,
            draft: { id: event.id, text: text || state.draft.text, through },
            drafts: [...state.drafts, state.draft],
          }
        : {
            ...next,
            calls,
            // One that only sends the draft says nothing: the last answer stays.
            reply: { text: text || state.reply.text, through },
            news: state.news.filter(({ id }) => id > told),
            agenda: event.agenda ?? state.agenda,
          }
    }
    case 'call_cancelled':
      return { ...next, calls: without(state.calls, event.purpose) }
    case 'call_failed': {
      const { through = 0, news } = state.calls[event.purpose] ?? {}
      return {
        ...next,
        calls: without(state.calls, event.purpose),
        errors: { ...state.errors, [event.purpose]: { message: event.error, through, ...(news && { news }) } },
      }
    }
    case 'action_started':
      return {
        ...next,
        action: { id: event.id, sendsAt: null, ...(event.name === 'send_message' && { message: true }) },
        unsentError: null,
      }
    case 'action_counting':
      return {
        ...next,
        action: {
          id: event.action,
          sendsAt: Date.parse(event.at) + event.ms,
          ...(state.action?.message && { message: true }),
        },
      }
    case 'action_held':
      return { ...next, action: { id: event.action, sendsAt: null, message: true, held: true } }
    case 'message_sent':
      return {
        ...next,
        action: null,
        // As in the backend, the next draft starts after it.
        ...(state.draft.through <= event.through && { draft: { id: null, text: '', through: event.through }, drafts: [] }),
      }
    case 'session_news': {
      // Whatever it did since, it doesn't wait for an approval that came before.
      const news = state.news.filter(({ approval }) => !approval)
      return { ...next, news: event.state === 'over' ? news : [...news, { id: event.id, approval: event.state === 'approval' }] }
    }
    case 'action_cancelled':
      return { ...next, action: null }
    case 'action_failed':
      // A message says so itself.
      return { ...next, action: null, unsentError: state.action?.message ? null : event.error }
    case 'edited':
      return {
        ...next,
        draft: { id: event.id, text: event.text, through: event.through, byHand: true },
        drafts: [...state.drafts, state.draft],
        unsentError: null,
      }
    case 'sent':
      return {
        ...EMPTY,
        last: event.id,
        // What was said and isn't in the draft goes on to the next one.
        heard: state.heard.filter(({ id }) => id > event.through),
        draft: { id: null, text: '', through: event.through },
        reply: { text: '', through: event.through },
        agenda: event.agenda ?? [],
      }
    default:
      return next
  }
}

/** The phrases weren't said to the panel: nor is there a draft that was written from them. */
function leaveOut(state: VoiceState, phrases: readonly number[]): VoiceState {
  const first = Math.min(...phrases)
  const drafts = [...state.drafts, state.draft].filter(({ through, byHand }) => byHand || through < first)
  return {
    ...state,
    heard: state.heard.filter(({ id }) => !phrases.includes(id)),
    draft: drafts.at(-1) ?? { id: null, text: '', through: 0 },
    drafts: drafts.slice(0, -1),
  }
}

/** More of a call's text, or all of it so far. */
export function addText(state: VoiceState, call: number, text: string, whole: boolean): VoiceState {
  const purpose = (['reply', 'draft'] as const).find((purpose) => state.calls[purpose]?.id === call)
  const running = purpose && state.calls[purpose]
  if (!running) return state
  return {
    ...state,
    calls: { ...state.calls, [purpose]: { ...running, text: whole ? text : running.text + text } },
  }
}

/** Whether something was said that wasn't answered, or isn't in the draft, and no call is on it. One
 * that failed isn't tried again by itself. */
export function isDue(state: VoiceState, purposes: readonly VoicePurpose[] = ['reply', 'draft']): boolean {
  const last = state.heard.at(-1)?.id
  if (last === undefined) return false
  return purposes.some(
    (purpose) =>
      state[purpose].through < last && !state.calls[purpose] && !(state.errors[purpose] && state.errors[purpose].through >= last),
  )
}

/** Whether the session did something since the event `after` that wasn't told, and no call is on it. */
export function hasNews({ news, calls, errors }: VoiceState, after: number): boolean {
  const last = news.at(-1)?.id ?? 0
  return last > after && !calls.reply && !(errors.reply && (errors.reply.news ?? 0) >= last)
}

/** The agenda in a few words: the topic that's on and its place, or how many are done. */
export function agendaLabel(agenda: readonly VoiceTopic[]): { topic: string; place: string } {
  const now = agenda.findIndex(({ state }) => state === 'now')
  if (now < 0) {
    const done = agenda.filter(({ state }) => state === 'done').length
    return { topic: 'Topics', place: `${done} of ${agenda.length} done` }
  }
  const { text } = agenda[now]
  return { topic: `${text.charAt(0).toUpperCase()}${text.slice(1)}`, place: `${now + 1} of ${agenda.length}` }
}

/** A reply's text, and the questions it lists (the lines that start with `- `). */
export function splitReply(reply: string): { text: string; questions: string[] } {
  const text: string[] = []
  const questions: string[] = []
  for (const line of reply.split('\n')) {
    const question = /^\s*[-*•]\s+(.*)$/.exec(line)
    if (question) questions.push(question[1])
    // The start of a question that's still coming, rather than text.
    else if (!/^\s*[-*•]?\s*$/.test(line)) text.push(line)
  }
  return { text: text.join('\n'), questions }
}
