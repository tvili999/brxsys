import type { Attachment, BoardEvent, Column, Run, RunStep } from '../api'
import type { Picked } from './shown'
import { formatDuration } from './times'

/** The kinds of entries there are to filter by. */
export type EntryGroup = 'moves' | 'runs' | 'edits'

/** What an entry shows happened, for its icon and colour. */
export type EntryLook =
  | 'created'
  | 'moved'
  | 'movedOnFailure'
  | 'edited'
  | 'linked'
  | 'attached'
  | 'deleted'
  | 'started'
  | 'running'
  | 'waiting'
  | 'succeeded'
  | 'failed'
  | 'stopped'
  | 'flagged'
  | 'unflagged'
  | 'other'

/** Something that happened to the task, as a line of the Activity tab. */
export type Entry = {
  /** Its newest event's id. */
  id: number
  at: string
  group: EntryGroup
  look: EntryLook
  /** Who or what did it, before the text. */
  who: string
  text: string
  /** The session it was done through; only its user can open it. */
  session: { pkg: string; id: number; mine: boolean } | null
  /** The run or step to see in Execution. */
  pick: Picked | null
}

/** What the page knows besides the events, to name what they're about. */
export type Known = {
  runs: Run[]
  /** The columns of the task's board. */
  columns: Pick<Column, 'id' | 'name'>[]
  attachments: Pick<Attachment, 'id' | 'filename'>[]
  me: string | null
}

type Data = Record<string, unknown>
type Said = Pick<Entry, 'look' | 'text'> & { who?: string; pick?: Picked }

const text = (value: unknown) => (typeof value === 'string' && value ? value : null)
const number = (value: unknown) => (typeof value === 'number' ? value : null)

/** A value short enough for a line. */
const cut = (value: string) => (value.length > 80 ? `${value.slice(0, 80)}…` : value)

/** The automation of a column, as the one who did something. */
const automation = (run: Run | undefined) => (run ? `${run.column_name} automation` : 'Automation')

function groupOf(kind: string): EntryGroup {
  if (kind === 'task.created' || kind === 'task.moved') return 'moves'
  return /^run\.|^task\.(un)?flagged$/.test(kind) ? 'runs' : 'edits'
}

const STEP_SUMMARIES = [
  ['started', /^#\d+: started “/],
  ['unstarted', /^#\d+: couldn't start “/],
  ['succeeded', /” succeeded$/],
  ['failed', /” failed$/],
] as const

/** What a `run.step` event says of its step. Before it was in the data, only the summary told. */
export const stepEvent = (event: BoardEvent) =>
  text(event.data?.what) ?? STEP_SUMMARIES.find(([, summary]) => summary.test(event.summary))?.[0] ?? null

/** `first`, `first and second`, `first, second and third`. */
const listed = (items: string[]) => (items.length < 2 ? items.join() : `${items.slice(0, -1).join(', ')} and ${items.at(-1)}`)

/** An event as an entry of its own. */
export function entryOf(event: BoardEvent, known: Known): Entry {
  const data = event.data ?? {}
  const group = groupOf(event.kind)
  const pkg = text(data.via)
  const id = number(data.session)
  const run = known.runs.find((run) => run.id === (number(data.run_id) ?? number(data.by_run)))
  const step = run?.steps.find((step) => step.id === data.step_id)
  const automated = event.kind.startsWith('run.') || number(data.run_id) !== null || number(data.by_run) !== null
  const said =
    (event.kind === 'run.step' ? sayStep(event, data, run, step) : event.kind.startsWith('run.') ? sayRun(event, run) : sayTask(event, data, known, run)) ??
    // Without the task's number that a step's starts with, or the session that's shown beside it.
    { look: 'other', text: ` ${event.summary.replace(/^#\d+: /, '').replace(` (via ${pkg} session ${id})`, '')}` }
  return {
    id: event.id,
    at: event.at,
    group,
    look: said.look,
    who: said.who ?? (automated ? automation(run) : event.actor),
    text: said.text,
    session: pkg && id !== null ? { pkg, id, mine: event.actor === known.me } : null,
    pick: said.pick ?? null,
  }
}

/** A change of the task; null for what's not known, or without what's needed to say it. */
function sayTask(event: BoardEvent, data: Data, known: Known, run: Run | undefined): Said | null {
  const column = (id: unknown) =>
    text(data.column) ??
    known.columns.find((column) => column.id === id)?.name ??
    known.runs.find((run) => run.column_id === id)?.column_name ??
    null
  switch (event.kind) {
    case 'task.created': {
      const to = column(data.column_id)
      const parent = number(data.parent_id)
      return to ? { look: 'created', text: ` created it in ${to}${parent === null ? '' : ` as a subtask of #${parent}`}` } : null
    }
    case 'task.moved': {
      const to = column(data.to_column)
      const board = text(data.board)
      if (!to || (data.from_board !== data.to_board && !board)) return null
      if (data.from_column === data.to_column) return { look: 'moved', text: ` reordered it in ${to}` }
      return { look: run?.status === 'failed' ? 'movedOnFailure' : 'moved', text: ` moved it to ${to}${board ? ` on “${board}”` : ''}` }
    }
    case 'task.updated': {
      const edited = sayEdit(data)
      return edited ? { look: 'edited', text: ` ${edited}` } : null
    }
    case 'task.deleted':
      return { look: 'deleted', text: ' deleted it' }
    case 'task.dependency_added':
    case 'task.dependency_removed': {
      const other = number(data.depends_on)
      if (other === null) return null
      return { look: 'linked', text: event.kind === 'task.dependency_added' ? ` made it wait on #${other}` : ` stopped it waiting on #${other}` }
    }
    case 'task.metadata_set': {
      const name = text(data.name)
      const after = text(data.after)
      const before = text(data.before)
      if (!name || !after) return null
      return { look: 'edited', text: before ? ` changed ${name} from “${cut(before)}” to “${cut(after)}”` : ` set ${name} to “${cut(after)}”` }
    }
    case 'task.metadata_removed':
      return text(data.name) ? { look: 'deleted', text: ` removed ${data.name}` } : null
    case 'task.flagged': {
      const flag = text(data.flag)
      if (!flag) return null
      // It says itself that the automation didn't start.
      if (data.reason === 'no_user') return { look: 'flagged', who: 'Automation', text: ` ${flag.replace(/^Automation /, '')}` }
      // The run's end, right below, gives the same reason.
      return { look: 'flagged', text: run?.reason === flag ? ' flagged it' : ` flagged it: ${flag}` }
    }
    case 'task.unflagged':
      return { look: 'unflagged', text: ' cleared the flag' }
    case 'attachment.created':
    case 'attachment.deleted': {
      const name = text(data.filename) ?? known.attachments.find((file) => file.id === data.attachment_id)?.filename
      if (!name) return null
      return event.kind === 'attachment.created' ? { look: 'attached', text: ` attached “${name}”` } : { look: 'deleted', text: ` removed the file “${name}”` }
    }
    default:
      return null
  }
}

function sayEdit(data: Data): string | null {
  const fields = Array.isArray(data.fields) ? data.fields.filter((field) => typeof field === 'string') : []
  if (!fields.length) return null
  if (fields.length > 1) return `edited its ${listed(fields)}`
  switch (fields[0]) {
    case 'parent':
      if (data.parent_id === undefined) return null
      return data.parent_id === null ? 'made it a task of its own' : `made it a subtask of #${data.parent_id}`
    case 'type':
      return text(data.type) && `changed its type to ${data.type}`
    default:
      return `edited the ${fields[0]}`
  }
}

function sayRun(event: BoardEvent, run: Run | undefined): Said | null {
  // The kanban does it by itself once the task is done. The event's actor is the user of the run,
  // who may not be the one who moved the task.
  if (event.kind === 'run.sessions_removed') return { look: 'deleted', text: ' deleted the sessions of its steps' }
  if (!run) return null
  const pick = { run: run.id, step: null }
  if (event.kind === 'run.started') {
    // Someone asked for it, rather than a move.
    if (event.data?.by_hand) return { look: 'started', who: event.actor, text: ` started the ${run.column_name} automation${event.data.again ? ' again' : ''}`, pick }
    return { look: 'started', text: ' started', pick }
  }
  if (event.kind !== 'run.ended') return null
  const took = run.ended_at && ` after ${formatDuration(run.started_at, run.ended_at)}`
  switch (event.data?.status) {
    case 'succeeded':
      return { look: 'succeeded', text: ` finished${took ?? ''}`, pick }
    case 'failed':
      return { look: 'failed', text: ` failed${took ?? ''}${run.reason && `: ${run.reason}`}`, pick }
    case 'stopped':
      // By someone, or because of what the reason says.
      if (run.reason.startsWith('stopped by ')) return { look: 'stopped', text: ` was ${run.reason}`, pick }
      return { look: 'stopped', text: ` was stopped${run.reason && `: ${run.reason}`}`, pick }
    default:
      return null
  }
}

/** What happened to a step. The entry of its start says how the step is until it has ended. */
function sayStep(event: BoardEvent, data: Data, run: Run | undefined, step: RunStep | undefined): Said | null {
  const pick = run && step ? { run: run.id, step: step.id } : undefined
  const name = text(data.step) ?? step?.name
  const what = stepEvent(event)
  if (!name || !what) return pick ? { look: 'other', text: `: ${event.summary.replace(/^#\d+: /, '')}`, pick } : null
  const who = step && step.round > 1 ? `${name} (attempt ${step.round})` : name
  const took = step?.started_at && step.ended_at ? ` after ${formatDuration(step.started_at, step.ended_at)}` : ''
  const say = (look: EntryLook, text: string) => ({ who, look, text: ` ${text}`, pick })
  switch (what) {
    case 'started':
      // Its run ended before it did.
      if (step?.status === 'stopped') return say('stopped', `was stopped${took}`)
      return step?.status === 'running' || step?.status === 'waiting' ? say('running', 'started and is still going') : say('started', 'started')
    case 'unstarted':
      return say('failed', 'couldn’t start')
    case 'succeeded':
      return say('succeeded', `finished${took}`)
    case 'failed':
      return say('failed', `failed${took}`)
    case 'waiting':
      return say('waiting', 'stopped without reporting; it may wait for an answer')
    case 'running':
      return say('running', 'is working again')
    case 'nudged': {
      const error = text(data.error)
      if (data.stopped_on === 'round_limit') return say('waiting', 'hit the round limit and was told to go on')
      if (data.stopped_on === 'error') return say('waiting', `stopped on an error${error ? ` (${error})` : ''} and was told to go on`)
      return say('waiting', 'stopped without reporting and was asked to finish')
    }
    default:
      return null
  }
}
