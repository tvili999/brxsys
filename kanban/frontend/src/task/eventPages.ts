import type { EventPage } from '../api'

export const NO_EVENTS: EventPage = { events: [], more: false }

/** The events held, with the latest ones asked for again. The older ones that were paged to stay. */
export function withLatest(held: EventPage, latest: EventPage): EventPage {
  const last = latest.events.at(-1)
  // Nothing older on the server, or so much is new that events in between are missing.
  if (!latest.more || !last || !held.events.length || last.id > held.events[0].id) return latest
  const older = held.events.filter((event) => event.id < last.id)
  return { events: [...latest.events, ...older], more: older.length ? held.more : latest.more }
}

/** The events held, with the page that was asked for before event `before`. */
export function withOlder(held: EventPage, older: EventPage, before: number): EventPage {
  // Something else came in its place meanwhile: the page doesn't follow it.
  if (held.events.at(-1)?.id !== before) return held
  return { events: [...held.events, ...older.events], more: older.more }
}
