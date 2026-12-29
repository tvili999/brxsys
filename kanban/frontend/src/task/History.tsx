import { formatTimeAgo } from '@brxsys/ui-kit'
import type { BoardEvent } from '../api'

/** Something that happened to the task, as a line of the timeline. */
export function HistoryItem({ event }: { event: BoardEvent }) {
  return (
    <li className="history">
      <span className="history-dot" />
      <span>
        <strong>{event.actor}</strong> {event.summary}
      </span>
      <time dateTime={event.at}>· {formatTimeAgo(event.at)}</time>
    </li>
  )
}
