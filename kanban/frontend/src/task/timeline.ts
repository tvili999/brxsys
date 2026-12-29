import type { BoardEvent, Comment } from '../api'

/** Which comments come first. */
export type CommentOrder = 'oldest' | 'newest'

/** The conversation in the order it's read in. */
export function orderComments(comments: Comment[], order: CommentOrder): Comment[] {
  const oldest = [...comments].sort((a, b) => a.created_at.localeCompare(b.created_at))
  return order === 'oldest' ? oldest : oldest.reverse()
}

/** What happened to the task, oldest first, without the comments: they have a tab of their own. */
export function historyOf(events: BoardEvent[]): BoardEvent[] {
  return events.filter((event) => !event.kind.startsWith('comment.')).sort((a, b) => a.at.localeCompare(b.at))
}
