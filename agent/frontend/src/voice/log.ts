/** What the debug view shows, made from the voice conversation's events: an entry for each phrase,
 * turn, call, spoken answer (and each of its pauses) and action, with its bars on the timeline, and the timeline's axis. All times are by the
 * clock of the events, in ms. */

import type { VoiceCut, VoiceEvent, VoicePurpose, VoiceStop, VoiceTiming } from '../api'
import type { Phrase } from './conversation'
import { timingOf, type Hearing } from './hearing'
import type { Ignored } from './recognition'
import { LANGUAGE_NAMES } from './sentences'

export const LANES = ['voice', 'text', 'reply', 'spoken', 'draft', 'actions'] as const
export type Lane = (typeof LANES)[number]

/** From when to when; null while it still goes on. */
type Span = { from: number; to: number | null }

export type Bar = Span & {
  lane: Lane
  /** `about`: its start or end is only when text came, as the recognizer didn't tell better. */
  look: 'voice' | 'about' | 'ignored' | 'text' | 'call' | 'pause' | 'cancelled' | 'failed' | 'action'
  /** A part that's only waiting: for a call's first text, or for the text of what was said. */
  waiting?: Span
}

export type Entry = {
  /** Stays the same while it goes on: a phrase's is by its key, the others' by their event. */
  id: string
  kind: 'phrase' | 'ignored' | 'turn' | VoicePurpose | 'spoken' | 'pause' | 'action' | 'news' | 'edit' | 'send'
  label: string
  at: number
  status: 'running' | 'done' | 'cancelled' | 'failed'
  timing: string
  text: string
  bars: Bar[]
  /** For a phrase: what it was understood as on the way, `before` its time (see `VoiceTiming`). */
  interims?: VoiceTiming['interims']
  leftOut?: number
  /** For a call: its events. */
  call?: Call
  /** What the details show as JSON. */
  source: unknown
}

export type CallEnd = Extract<VoiceEvent, { kind: 'call_finished' | 'call_cancelled' | 'call_failed' }>
export type Call = { started: Extract<VoiceEvent, { kind: 'call_started' }>; end: CallEnd | null }

/** No call takes longer (see `CALL_TIMEOUT` in the backend). One that seems to was cut off by a restart
 * of the backend, which only marked it once it was up again. */
const MAX_CALL_MS = 125_000

export const seconds = (ms: number) => `${(Math.max(0, ms) / 1000).toFixed(1)} s`

/** How a phrase's voice became text, with only what's known of it. */
function phraseTiming({ speech_start, speech_end, took, interims }: VoiceTiming): string {
  const recognized = took === undefined ? '' : `, recognized in ${took} ms`
  if (speech_start !== null && speech_end !== null) {
    return `${seconds(speech_start - speech_end)} of voice, text after ${seconds(speech_end)}${recognized}`
  }
  if (speech_end !== null) return `text ${seconds(speech_end)} after the voice`
  if (speech_start !== null) return `text ${seconds(speech_start)} after the voice began`
  return interims.length > 0 ? `${seconds(interims[0].before)} from first to final text` : ''
}

/** A phrase's bars, by its final text's time (or by now, for one that's still being said). */
function phraseBars(final: number, { speech_start, speech_end, took, interims }: VoiceTiming, over: boolean): Bar[] {
  const bars: Bar[] = []
  const end = over ? final : null
  const first = interims.at(0)?.before
  const start = speech_start ?? first ?? speech_end
  if (start !== null && start !== undefined) {
    // Without its end from the recognizer, the voice went on at least until the last text changed.
    const to = speech_end !== null ? final - speech_end : over ? final - (interims.at(-1)?.before ?? 0) : null
    const known = speech_start !== null && (speech_end !== null || !over)
    bars.push({ lane: 'voice', look: known ? 'voice' : 'about', from: final - start, to })
  }
  const text = first ?? speech_end ?? (over ? 0 : null)
  if (text !== null) {
    const from = final - text
    let waiting = speech_end === null ? undefined : { from: Math.max(from, final - speech_end), to: end }
    // It waited for the pause, for what came before it and on the way; the rest is recognizing.
    if (waiting && took !== undefined) waiting = { ...waiting, to: Math.max(waiting.from, final - took) }
    bars.push({ lane: 'text', look: 'text', from, to: end, waiting })
  }
  return bars
}

const NO_TIMING: VoiceTiming = { waited: 0, speech_start: null, speech_end: null, interims: [], left_out: 0 }

function phraseEntry(number: number, key: string, text: string, final: number, timing: VoiceTiming, source: unknown): Entry {
  return {
    id: `phrase-${key}`,
    kind: 'phrase',
    label: `Phrase ${number}`,
    at: final,
    status: 'done',
    timing: phraseTiming(timing),
    text,
    bars: phraseBars(final, timing, true),
    interims: timing.interims,
    leftOut: timing.left_out,
    source,
  }
}

const LABELS: Record<VoicePurpose, string> = { reply: 'Reply', draft: 'Draft' }

function callEntry({ started, end }: Call, first: number | null): Entry {
  const from = Date.parse(started.at)
  const ended = end && Date.parse(end.at)
  const lost = ended !== null && ended - from > MAX_CALL_MS
  const to = lost ? (first ?? from) : ended
  const status = !end ? 'running' : end.kind === 'call_finished' ? 'done' : end.kind === 'call_failed' ? 'failed' : 'cancelled'
  const usage = end?.kind === 'call_finished' ? end.usage : null
  const timing = [
    started.branch ? `in a branch${started.effort ? `, ${started.effort} effort` : ''}` : '',
    first !== null ? `first text after ${seconds(first - from)}` : status === 'running' ? 'waiting for text' : '',
    to === null || lost ? '' : `${status === 'done' ? 'done' : status} after ${seconds(to - from)}`,
    started.branch && usage ? `${usage.cache_read} tokens from the cache` : '',
  ]
  return {
    id: `event-${started.id}`,
    kind: started.purpose,
    label: LABELS[started.purpose],
    at: from,
    status,
    timing: timing.filter(Boolean).join(', '),
    text: !end
      ? ''
      : end.kind === 'call_failed'
        ? [end.error, end.text].filter(Boolean).join(': ')
        : end.kind === 'call_finished' && end.not_for_me
          ? '[not for me]'
          : end.text ||
            (end.kind === 'call_finished' ? (end.tool ? `Calls ${end.tool}` : end.message ? 'Passes a message on' : '') : ''),
    bars: [
      {
        lane: started.purpose,
        look: status === 'cancelled' || status === 'failed' ? status : 'call',
        from,
        to,
        waiting: { from, to: first ?? to },
      },
    ],
    call: { started, end },
    source: started,
  }
}

type ActionEvent<Kind> = Extract<VoiceEvent, { kind: Kind }>
type Action = {
  started: ActionEvent<'action_started'>
  counting: ActionEvent<'action_counting'> | null
  /** The user talked on since. */
  held?: boolean
  end: ActionEvent<'action_cancelled' | 'action_failed' | 'sent' | 'message_sent'> | null
}

const STOPS: Record<VoiceStop, string> = {
  user: 'Cancelled by the user',
  speech: 'Cancelled, as the user talked on',
  edit: 'Cancelled, as the user edited the draft',
  answer: 'Changed or withdrawn by the next answer',
  left: 'Cancelled, as the panel was closed or reloaded',
  restart: 'Cancelled, as the agent restarted',
}

const NEWS: Record<ActionEvent<'session_news'>['state'], string> = {
  done: 'the session finished',
  asks: 'the session waits for an answer',
  failed: 'the session’s work failed',
  approval: 'the session waits for an approval',
  over: 'the session doesn’t wait any more',
}

/** How an action goes, or went. */
function actionText({ counting, held, end }: Action): string {
  switch (end?.kind) {
    case 'sent':
      return 'Sent the draft'
    case 'message_sent':
      return end.queued ? `In the session’s queue: ${end.text}` : `Sent: ${end.text}`
    case 'action_cancelled':
      return STOPS[end.by]
    case 'action_failed':
      return `Nothing sent: ${end.error}`
    default:
      if (held) return 'Waits for the next answer, as the user talked on'
      return counting ? `Sends in ${seconds(counting.ms)}, unless it’s cancelled` : 'Waits for the draft'
  }
}

function actionEntry(action: Action): Entry {
  const { started, counting, end } = action
  const from = Date.parse(started.at)
  const status = !end ? 'running' : end.kind === 'sent' || end.kind === 'message_sent' ? 'done' : end.kind === 'action_failed' ? 'failed' : 'cancelled'
  // A restart is only noted once the agent is up again.
  const cutOff = end?.kind === 'action_cancelled' && end.by === 'restart'
  const counted = counting && Date.parse(counting.at)
  const to = end && (cutOff ? (counted ?? from) : Date.parse(end.at))
  return {
    id: `event-${started.id}`,
    kind: 'action',
    label: 'Action',
    at: from,
    status,
    timing: started.name,
    text: actionText(action),
    bars: [
      {
        lane: 'actions',
        look: status === 'cancelled' || status === 'failed' ? status : 'action',
        from,
        to,
        waiting: { from, to: counted ?? to },
      },
    ],
    source: action,
  }
}

type Speaking = { started: ActionEvent<'speaking_started'>; end: ActionEvent<'speaking_ended'> | null }

const CUTS: Record<VoiceCut, string> = {
  speech: 'cut off, as the user talked',
  click: 'cut off by the user’s tap or key',
  sent: 'cut off, as the draft is sent',
  off: 'cut off, as it was turned off',
  headphones: 'cut off, as the headphones were taken off',
  left: 'cut off, as the panel was closed',
  cancelled: 'cut off, as the answer was',
  next: 'cut off by the next answer',
  failed: 'failed',
}

/** An answer that's read aloud. One whose end never came (its page was gone) is `lost`. */
function speakingEntry(speaking: Speaking, lost = false): Entry {
  const { started, end } = speaking
  const from = Date.parse(started.at) - started.waited
  const to = end ? Math.max(from, Date.parse(end.at) - end.waited) : lost ? from : null
  const status = !end ? (lost ? 'cancelled' : 'running') : !end.by ? 'done' : end.by === 'failed' ? 'failed' : 'cancelled'
  const how = !end ? (lost ? 'its end isn’t known' : 'being read') : `${seconds(to! - from)}${end.by ? `, ${CUTS[end.by]}` : ''}`
  const voice = started.voice ? `${started.voice.voice} of ${started.voice.provider}` : 'the browser’s voice'
  return {
    id: `event-${started.id}`,
    kind: 'spoken',
    label: 'Spoken',
    at: from,
    status,
    timing: how,
    text: [end?.error, end?.text ?? `${LANGUAGE_NAMES[started.language]}, ${voice}`].filter(Boolean).join(': '),
    bars: [{ lane: 'spoken', look: status === 'cancelled' || status === 'failed' ? status : 'call', from, to }],
    source: speaking,
  }
}

/** A pause of an answer that's read aloud, at a sound: whether it was the user, to interrupt it. */
function pauseEntry(event: ActionEvent<'speaking_paused'>): Entry {
  const { id, ms, by, heard, waited } = event
  const to = Date.parse(event.at) - waited
  return {
    id: `event-${id}`,
    kind: 'pause',
    label: 'Pause',
    at: to - ms,
    status: 'done',
    timing: `${seconds(ms)}, ${by === 'speech' ? 'the user interrupted' : by ? CUTS[by] : 'then it went on'}`,
    text: heard ? `Heard: ${heard}` : 'No words were heard',
    bars: [{ lane: 'spoken', look: 'pause', from: to - ms, to }],
    source: event,
  }
}

/** Which phrases a turn has: the ones said since the last. */
function turnText(from: number, to: number): string {
  if (from > to) return 'Asks the model again, or for the news'
  if (from === to) return `Phrase ${to} goes to the model`
  return `Phrases ${from} ${to - from === 1 ? 'and' : 'to'} ${to} go to the model`
}

/** The entries of the events from the first on, in their order. */
export function entriesOf(events: readonly VoiceEvent[]): Entry[] {
  const entries: Entry[] = []
  /** Where each call's entry is, with what's known of it. */
  const calls = new Map<number, { index: number; call: Call; first: number | null }>()
  const actions = new Map<number, { index: number; action: Action }>()
  /** Adds to an action, whose entry tells all of it. */
  const goOn = (id: number, changes: Partial<Action>) => {
    const known = actions.get(id)
    if (!known) return
    known.action = { ...known.action, ...changes }
    entries[known.index] = actionEntry(known.action)
  }
  /** The answer read last, while its end is still to come. */
  let speaking: { index: number; started: Speaking['started'] } | null = null
  let phrases = 0
  let turned = 0
  let lastFinal = 0
  for (const event of events) {
    const at = Date.parse(event.at)
    const base = { id: `event-${event.id}`, at, status: 'done' as const, bars: [], source: event }
    switch (event.kind) {
      case 'heard': {
        const timing = event.timing ?? NO_TIMING
        lastFinal = at - timing.waited
        phrases += 1
        entries.push(phraseEntry(phrases, event.key, event.text, lastFinal, timing, event))
        break
      }
      case 'for_me':
        phrases += 1
        lastFinal = at
        entries.push({ ...base, kind: 'phrase', label: `Phrase ${phrases}`, timing: 'was for it, as the user said', text: event.text })
        break
      case 'turn_ended':
        entries.push({
          ...base,
          kind: 'turn',
          label: 'Turn ends',
          timing: phrases > turned ? `${seconds(at - lastFinal)} after the last text` : '',
          text: turnText(turned + 1, phrases),
        })
        turned = phrases
        break
      case 'call_started': {
        const call = { started: event, end: null }
        calls.set(event.id, { index: entries.length, call, first: null })
        entries.push(callEntry(call, null))
        break
      }
      case 'first_text':
      case 'call_finished':
      case 'call_cancelled':
      case 'call_failed': {
        const known = calls.get(event.call)
        if (!known) break
        if (event.kind === 'first_text') known.first = at
        else known.call = { ...known.call, end: event }
        entries[known.index] = callEntry(known.call, known.first)
        break
      }
      case 'action_started': {
        const action = { started: event, counting: null, end: null }
        actions.set(event.id, { index: entries.length, action })
        entries.push(actionEntry(action))
        break
      }
      case 'speaking_started':
        if (speaking) entries[speaking.index] = speakingEntry({ started: speaking.started, end: null }, true)
        speaking = { index: entries.length, started: event }
        entries.push(speakingEntry({ started: event, end: null }))
        break
      case 'speaking_paused':
        entries.push(pauseEntry(event))
        break
      case 'speaking_ended':
        if (speaking?.started.id !== event.speaking) break
        entries[speaking.index] = speakingEntry({ started: speaking.started, end: event })
        speaking = null
        break
      case 'action_counting':
        goOn(event.action, { counting: event, held: false })
        break
      case 'action_held':
        goOn(event.action, { held: true })
        break
      case 'message_sent':
      case 'action_cancelled':
      case 'action_failed':
        goOn(event.action, { end: event })
        break
      case 'session_news':
        entries.push({
          ...base,
          kind: 'news',
          label: 'News',
          timing: NEWS[event.state],
          text: [event.error, event.text].filter(Boolean).join(': '),
        })
        break
      case 'edited':
      case 'sent': {
        const sent = event.kind === 'sent'
        if (sent && event.action !== undefined) goOn(event.action, { end: event })
        entries.push({
          ...base,
          kind: sent ? 'send' : 'edit',
          label: sent ? 'Sent' : 'Edited',
          timing: sent ? 'to the session' : 'by hand',
          text: event.text,
          bars: [{ lane: 'actions', look: 'action', from: at, to: at }],
        })
        break
      }
    }
  }
  return entries
}

/** The entries with those of the voices that were ignored between them, by their time. Only this page knows
 * of these, by its own clock. */
export function withIgnored(entries: readonly Entry[], ignored: readonly Ignored[], skew: number): Entry[] {
  const all: Entry[] = []
  let next = 0
  const add = (until: number) => {
    for (; next < ignored.length && ignored[next].end + skew <= until; next++) {
      const { start, end, score } = ignored[next]
      const [from, to] = [start + skew, end + skew]
      all.push({
        id: `ignored-${start}`,
        kind: 'ignored',
        label: 'Ignored',
        at: to,
        status: 'done',
        timing: seconds(end - start),
        text: `Another voice, ${score === null ? 'not compared with yours' : `${Math.round(Math.max(0, score) * 100)}% like yours`}`,
        bars: [{ lane: 'voice', look: 'ignored', from, to }],
        source: { start: new Date(from).toISOString(), end: new Date(to).toISOString(), score },
      })
    }
  }
  for (const entry of entries) {
    add(entry.at)
    all.push(entry)
  }
  add(Infinity)
  return all
}

/** The entries of what the page has and the events don't yet: phrases on their way to the backend, and
 * the one being said. `skew` is how far the events' clock is ahead of the page's. */
export function liveEntries(stored: readonly Entry[], unsent: readonly Phrase[], hearing: Hearing | null, skew: number): Entry[] {
  const known = new Set(stored.filter(({ kind }) => kind === 'phrase').map(({ id }) => id))
  let number = known.size
  const entries: Entry[] = []
  for (const { key, text, language, hearing, at } of unsent) {
    if (known.has(`phrase-${key}`)) continue
    const timing = timingOf(hearing, at, at)
    number += 1
    entries.push(phraseEntry(number, key, text, at + skew, timing, { key, text, language, timing, stored: false }))
  }
  if (hearing) {
    const { key, speechStart, speechEnd, interims } = hearing
    const last = Math.max(speechStart ?? 0, speechEnd ?? 0, interims.at(-1)?.at ?? 0)
    const timing = timingOf(hearing, last, last)
    entries.push({
      ...phraseEntry(number + 1, key, interims.at(-1)?.text ?? '', last + skew, timing, { key, timing, stored: false }),
      status: 'running',
      timing: speechEnd !== null ? 'turning voice into text' : 'being said',
      bars: phraseBars(last + skew, timing, false),
    })
  }
  return entries
}

/** The axis: how many px a ms is; quiet times longer than this are cut out, and how wide the cut is. */
const PX_PER_MS = 0.07
const QUIET_MS = 5_000
const CUT_PX = 64
/** The room after the last thing before a cut, or at the end. */
const AFTER_MS = 800
const TICK_MS = 2_000

type Segment = { from: number; to: number; x: number }
export type Axis = { segments: Segment[]; width: number }

/** The end of a bar, for one that still goes on: now, as far as it can be. */
export const endOf = ({ from, to }: Span, now: number) => to ?? Math.min(Math.max(from, now), from + MAX_CALL_MS)

/** One axis for all the bars, without the long quiet times between them: conversations go on over
 * days. */
export function axisOf(bars: readonly Bar[], now: number): Axis {
  const spans = bars.map((bar) => ({ from: bar.from, to: endOf(bar, now) })).sort((a, b) => a.from - b.from)
  const segments: Segment[] = []
  for (const { from, to } of spans) {
    const last = segments.at(-1)
    if (last && from - last.to <= QUIET_MS) last.to = Math.max(last.to, to)
    else segments.push({ from, to, x: last ? segmentEnd(last) + CUT_PX : 0 })
  }
  const last = segments.at(-1)
  return { segments, width: last ? segmentEnd(last) : 0 }
}

const segmentEnd = ({ from, to, x }: Segment) => x + (to - from + AFTER_MS) * PX_PER_MS

/** Where a time is on the axis, in px. */
export function xOf({ segments }: Axis, time: number): number {
  let low = 0
  let high = segments.length - 1
  while (low < high) {
    const middle = (low + high + 1) >> 1
    if (segments[middle].from <= time) low = middle
    else high = middle - 1
  }
  const segment = segments[low]
  if (!segment) return 0
  return Math.min(segment.x + Math.max(0, time - segment.from) * PX_PER_MS, segmentEnd(segment))
}

/** The axis' marks between two places on it: the times, from `start` on, and the cuts. */
export function marksOf({ segments }: Axis, start: number, left: number, right: number) {
  const ticks: { x: number; time: number }[] = []
  const cuts: { x: number; width: number; quiet: number }[] = []
  for (const [index, segment] of segments.entries()) {
    const end = segmentEnd(segment)
    if (segment.x > right) break
    const next = segments.at(index + 1)
    if (next && next.x >= left) cuts.push({ x: end, width: CUT_PX, quiet: next.from - segment.to })
    if (end < left) continue
    const shown = segment.from + Math.max(0, left - segment.x) / PX_PER_MS
    for (let time = Math.ceil((shown - start) / TICK_MS) * TICK_MS; ; time += TICK_MS) {
      const x = segment.x + (start + time - segment.from) * PX_PER_MS
      if (x > Math.min(end, right)) break
      ticks.push({ x, time })
    }
  }
  return { ticks, cuts }
}

/** When the conversation started: the times shown count from it. */
export function startOf(entries: readonly Entry[]): number {
  let start = Infinity
  for (const { at, bars } of entries) start = Math.min(start, at, ...bars.map(({ from }) => from))
  return start === Infinity ? 0 : start
}

/** A time since the start: `0:43`, with `tenths` `0:43.6`, and with hours once there are. */
export function clock(ms: number, tenths = false): string {
  const all = Math.max(0, Math.floor(ms / 100))
  const [s, m, h] = [Math.floor(all / 10) % 60, Math.floor(all / 600) % 60, Math.floor(all / 36_000)]
  const two = (value: number) => String(value).padStart(2, '0')
  return `${h > 0 ? `${h}:${two(m)}` : m}:${two(s)}${tenths ? `.${all % 10}` : ''}`
}

/** About how long a quiet time was. */
export function roughly(ms: number): string {
  const s = Math.round(ms / 1000)
  if (s < 60) return `${s} s`
  if (s < 3_600) return `${Math.round(s / 60)} min`
  if (s < 86_400) return `${Math.round(s / 3_600)} h`
  const days = Math.round(s / 86_400)
  return days === 1 ? '1 day' : `${days} days`
}
