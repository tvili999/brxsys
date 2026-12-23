import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { api, type PackageUi } from '../api'
import type { UisInfo } from './uis'

type Loaded = { session: number; uis: ReadonlyMap<number, PackageUi> }

/**
 * The UIs of the session shown, loaded again when it changes: a message (an answer given on another
 * page is one), its run starting or ending, or a reply linking one that isn't known yet. `send`
 * gives the user's answer to the backend.
 */
export function useUis(
  session: number | null,
  { updatedAt, running }: { updatedAt: string | undefined; running: boolean },
  send: (session: number, ui: number, result: unknown) => Promise<void>,
): UisInfo | null {
  const [loaded, setLoaded] = useState<Loaded | null>(null)
  /** The session shown last, whose UIs an answer from the backend is still for. */
  const shown = useRef(session)
  /** The missing ones asked for already. */
  const asked = useRef(new Set<number>())

  const load = useCallback((session: number) => {
    api.uis(session).then(
      (list) => {
        if (shown.current !== session) return
        setLoaded((current) => {
          const known = current?.session === session ? current.uis : null
          // An answer given meanwhile isn't undone by a list from before it.
          const uis = list.map((ui) => {
            const kept = known?.get(ui.id)
            return ui.answered_at === null && kept?.answered_at ? kept : ui
          })
          return { session, uis: new Map(uis.map((ui) => [ui.id, ui])) }
        })
      },
      // Tried again with the session's next change.
      () => {},
    )
  }, [])

  useEffect(() => {
    shown.current = session
    if (session !== null) load(session)
  }, [session, updatedAt, running, load])

  const latestSend = useRef(send)
  useEffect(() => {
    latestSend.current = send
  })

  const uis = loaded !== null && loaded.session === session ? loaded.uis : null
  return useMemo(() => {
    if (session === null) return null
    return {
      uis,
      onMissing: (id) => {
        if (asked.current.has(id)) return
        asked.current.add(id)
        load(session)
      },
      onAnswer: async (id, result) => {
        try {
          await latestSend.current(session, id, result)
        } catch (err) {
          // Answered on another page, maybe: its answer shows then.
          load(session)
          throw err
        }
        setLoaded((current) => {
          const ui = current?.session === session ? current.uis.get(id) : undefined
          if (!current || !ui) return current
          const answered = { ...ui, answer: result, answered_at: new Date().toISOString() }
          return { ...current, uis: new Map(current.uis).set(id, answered) }
        })
      },
    }
  }, [session, uis, load])
}
