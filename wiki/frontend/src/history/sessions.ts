import { useEffect, useRef, useState } from 'react'
import { session } from '../session'

/** What a change says about the session it was made in: the package it's in, and its id. */
export type Made = { package: string | null; session_id: number | null }

/** Who made a change: the person, or the agent (or another package) for them. */
export function whoMade(username: string, { package: name, session_id: session }: Made): string {
  if (name === null) return username
  return `${session === null ? name.charAt(0).toUpperCase() + name.slice(1) : 'Agent'}, for ${username}`
}

type Titles = ReadonlyMap<string, ReadonlyMap<number, string>>

/** The viewer's own sessions in a package, with their titles. Empty when it has none to give. */
async function sessionsOf(name: string): Promise<Map<number, string>> {
  const titles = new Map<number, string>()
  try {
    const response = await session.fetch(`../${encodeURIComponent(name)}/api/sessions`)
    const list: unknown = response.ok ? await response.json() : []
    for (const item of Array.isArray(list) ? (list as { id?: unknown; title?: unknown }[]) : []) {
      if (typeof item?.id === 'number' && typeof item.title === 'string') titles.set(item.id, item.title)
    }
  } catch {
    // Not there, or not a package with sessions: they're shown without a link.
  }
  return titles
}

/**
 * The titles of the sessions that made some changes, for those the viewer can open. Someone else's
 * sessions and deleted ones have none.
 */
export function useSessionTitles(changes: readonly Made[]): (change: Made) => string | undefined {
  const [titles, setTitles] = useState<Titles>(new Map())
  /** The sessions looked for already: one that wasn't there isn't asked for with every render. */
  const asked = useRef(new Set<string>())

  useEffect(() => {
    const packages = new Set<string>()
    for (const { package: name, session_id: id } of changes) {
      if (name === null || id === null || asked.current.has(`${name}/${id}`)) continue
      asked.current.add(`${name}/${id}`)
      packages.add(name)
    }
    for (const name of packages) void sessionsOf(name).then((found) => setTitles((before) => new Map(before).set(name, found)))
  }, [changes])

  return ({ package: name, session_id: id }) => (name === null || id === null ? undefined : titles.get(name)?.get(id))
}
