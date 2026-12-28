import { formatTimeAgo } from '@brxsys/ui-kit'
import type { BoardEvent } from '../api'

/** What happened to the task, oldest first. */
export function History({ events }: { events: BoardEvent[] }) {
  if (!events.length) return <p className="muted">Nothing has happened yet.</p>
  return (
    <ol className="timeline">
      {events.map((event) => (
        <HistoryItem key={event.id} event={event} />
      ))}
    </ol>
  )
}

/** Something that happened to the task, as a line of the timeline. */
function HistoryItem({ event }: { event: BoardEvent }) {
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
