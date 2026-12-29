import type { BoardEvent, Comment } from '../api'

export type TimelineItem =
  | { kind: 'comment'; key: string; at: string; comment: Comment }
  | { kind: 'event'; key: string; at: string; event: BoardEvent }

export const FILTERS = ['All', 'Comments', 'History'] as const
export type Filter = (typeof FILTERS)[number]

/** Comments and history in one timeline, oldest first. */
export function timeline(comments: Comment[], events: BoardEvent[], filter: Filter): TimelineItem[] {
  const items: TimelineItem[] = []
  if (filter !== 'History') {
    items.push(...comments.map((comment) => ({ kind: 'comment' as const, key: `c${comment.id}`, at: comment.created_at, comment })))
  }
  if (filter !== 'Comments') {
    // Comments are shown themselves; their events would only repeat them.
    const history = events.filter((event) => !event.kind.startsWith('comment.'))
    items.push(...history.map((event) => ({ kind: 'event' as const, key: `e${event.id}`, at: event.at, event })))
  }
  return items.sort((a, b) => a.at.localeCompare(b.at))
}
