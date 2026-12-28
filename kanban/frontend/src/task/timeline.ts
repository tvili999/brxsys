import type { BoardEvent, Comment } from '../api'

/** The conversation, oldest first. */
export function orderComments(comments: Comment[]): Comment[] {
  return [...comments].sort((a, b) => a.created_at.localeCompare(b.created_at))
}

/** What happened to the task, oldest first, without the comments: they have a tab of their own. */
export function historyOf(events: BoardEvent[]): BoardEvent[] {
  return events.filter((event) => !event.kind.startsWith('comment.')).sort((a, b) => a.at.localeCompare(b.at))
}
