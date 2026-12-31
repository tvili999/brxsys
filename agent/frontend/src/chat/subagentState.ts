import type { Tone } from '@brxsys/ui-kit'
import { createContext } from 'react'
import type { Message, Session, SubagentState, SubagentStatus, ToolResultBlock } from '../api'

/** The tools that start subagents and wait for them, as a run calls them. */
export const START_TOOL = 'agents_start'
export const WAIT_TOOL = 'agents_wait'

/** What a conversation knows about the subagents its runs start. */
export type SubagentsInfo = {
  /** The user's sessions, subagents among them. */
  sessions: Session[]
  /** The latest state of each subagent from the parent's run, also the last ones after it. */
  live: Record<number, SubagentState>
  /** Whether the parent's run goes on: a subagent not listed yet is starting, not gone. */
  running: boolean
  /** Opens a subagent's conversation. */
  onOpen: (id: number) => void
}

/** What a waiting call told of a subagent: its status then, and its report once it had ended. */
export type WaitReport = { id: number; status: string; report: string | null; error: string | null }

export type Context = SubagentsInfo & {
  reports: Map<number, WaitReport>
  /** The titles the start calls gave, by session id, for subagents the list doesn't have yet. */
  titles: Map<number, string>
}

export const SubagentsContext = createContext<Context | null>(null)

/** A subagent's status as a person reads it. */
export function statusLabel(status: SubagentStatus): string {
  switch (status) {
    case 'starting':
      return 'Starting'
    case 'running':
      return 'Running'
    case 'waiting_for_approval':
      return 'Waiting for approval'
    case 'done':
      return 'Done'
    case 'failed':
      return 'Failed'
    case 'stopped':
      return 'Stopped'
    case 'deleted':
      return 'Deleted'
    default:
      // A status this page doesn't know yet, shown as it came.
      return status.replace(/_/g, ' ')
  }
}

export function statusTone(status: SubagentStatus): Tone {
  switch (status) {
    case 'starting':
    case 'running':
      return 'blue'
    case 'waiting_for_approval':
      return 'peach'
    case 'done':
      return 'green'
    case 'failed':
      return 'rose'
    default:
      return 'neutral'
  }
}

/** What the parent's run last told of a subagent, while it's still true: once the run is over, only
 * an end is. One still running then goes on, and the session list tells how. */
export function liveState(
  live: Record<number, SubagentState>,
  running: boolean,
  id: number | null,
): SubagentState | undefined {
  const state = id === null ? undefined : live[id]
  return state && (running || isOver(state.status)) ? state : undefined
}

export const isOver = (status: SubagentStatus) => status === 'done' || status === 'failed' || status === 'stopped'

/** The JSON a tool's result holds, or null when it holds something else. */
function resultJson(result: ToolResultBlock | null): Record<string, unknown> | null {
  if (!result || result.is_error) return null
  const text = result.content
    .filter((block) => block.type === 'text')
    .map((block) => block.text)
    .join('')
  try {
    const value = JSON.parse(text) as unknown
    return value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : null
  } catch {
    return null
  }
}

/** What started a subagent: its session id and model, from the start call's result. */
export function parseStart(result: ToolResultBlock | null): { id: number; model: string | null; effort: string | null } | null {
  const json = resultJson(result)
  if (!json || typeof json.id !== 'number') return null
  return {
    id: json.id,
    model: typeof json.model === 'string' ? json.model : null,
    effort: typeof json.effort === 'string' ? json.effort : null,
  }
}

/** What a wait call told of each subagent. */
export function parseWait(result: ToolResultBlock | null): WaitReport[] {
  const list = resultJson(result)?.subagents
  if (!Array.isArray(list)) return []
  return list.flatMap((entry: unknown) => {
    if (!entry || typeof entry !== 'object') return []
    const { id, status, report, error } = entry as Record<string, unknown>
    if (typeof id !== 'number' || typeof status !== 'string') return []
    return [
      {
        id,
        status,
        report: typeof report === 'string' ? report : null,
        error: typeof error === 'string' ? error : null,
      },
    ]
  })
}

/** The ids a wait call waits for, or null when its input has none that make sense. */
export function waitIds(input: Record<string, unknown>): number[] | null {
  const ids = input.ids
  if (!Array.isArray(ids) || ids.length === 0 || !ids.every((id) => typeof id === 'number')) return null
  return ids as number[]
}

/** The title each start call gave its subagent, by the session id its result names. */
export function startTitles(
  messages: Pick<Message, 'content'>[],
  results: Map<string, ToolResultBlock>,
): Map<number, string> {
  const titles = new Map<number, string>()
  for (const message of messages) {
    for (const block of message.content) {
      if (block.type !== 'tool_use' || block.name !== START_TOOL) continue
      const started = parseStart(results.get(block.id) ?? null)
      if (started && typeof block.input.title === 'string') titles.set(started.id, block.input.title)
    }
  }
  return titles
}

/** The latest report of each subagent, from the wait calls' results in the order they were made. */
export function waitReports(
  messages: Pick<Message, 'content'>[],
  results: Map<string, ToolResultBlock>,
): Map<number, WaitReport> {
  const reports = new Map<number, WaitReport>()
  for (const message of messages) {
    for (const block of message.content) {
      if (block.type !== 'tool_use' || block.name !== WAIT_TOOL) continue
      for (const report of parseWait(results.get(block.id) ?? null)) {
        // A later wait's "running" doesn't take away an earlier one's report.
        const known = reports.get(report.id)
        reports.set(report.id, { ...report, report: report.report ?? known?.report ?? null })
      }
    }
  }
  return reports
}
