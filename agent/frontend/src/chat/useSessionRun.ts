import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import {
  addToReply,
  api,
  ApiError,
  isToolResults,
  isTransient,
  type ContentBlock,
  type ContextSize,
  type Message,
  type MessagePage,
  type RunEvent,
  type StreamOptions,
  type SubagentState,
  type ToolResultBlock,
} from '../api'
import type { Approval } from './Conversation'

/** A run followed on this page. */
export type Live = {
  running: boolean
  /** The run compacts the session rather than answering; kept after it when it failed. */
  compacting: boolean
  /** The reply until it's stored; each reply of the run in turn. */
  reply: ContentBlock[]
  /** What the reply's parts are keyed by, also once it's stored (see `messageKey`). */
  replyKey: string
  /** Why the last run failed. */
  error: string | null
  /** Why the run's last compaction by itself failed (the run went on without it). */
  compactError: string | null
  /** The tool call that waits for the user's approval. */
  approval: Approval | null
  /** The call that runs now; the reply's later calls wait their turn. */
  current: string | null
  /** Results of the reply's calls that finished, by call id, until they're stored. */
  results: Record<string, ToolResultBlock>
  /** The latest state of each subagent that told the run how it goes, by session id; kept after
   * it, for the ones that ended by then. */
  subagents: Record<number, SubagentState>
  /** The run folded the work before its message, as the fold of this number. */
  folded: number | null
  /** The newest message the last run knew of; a newer one makes its error out of date. */
  newest: number
  /** Its stream broke off (or went silent), and it's being followed again. */
  reconnecting: boolean
}

export const NO_RESULTS: Record<string, ToolResultBlock> = {}
const NO_SUBAGENTS: Record<number, SubagentState> = {}

export const IDLE: Live = {
  running: false,
  compacting: false,
  reply: [],
  replyKey: 'reply',
  error: null,
  compactError: null,
  approval: null,
  current: null,
  results: NO_RESULTS,
  subagents: NO_SUBAGENTS,
  folded: null,
  newest: 0,
  reconnecting: false,
}

/** The keys of the replies that came while this page followed them, by the id of their stored
 * message: they keep it, so nothing in them starts over when they're stored (a UI's page would load
 * again, and lose what the user typed in it). */
const storedKeys = new Map<number, string>()
let replies = 0
const nextReplyKey = () => `r${++replies}`

/** What a stored message's parts are keyed by. */
export function messageKey(id: number): string {
  return storedKeys.get(id) ?? `m${id}`
}

/** How long to wait before following a run again after its stream broke off, in ms: doubled after
 * each try that fails, up to the most. */
const RECONNECT_MIN_MS = 1_000
const RECONNECT_MAX_MS = 15_000
/** A stream that lasted this long before it broke off worked: the wait starts over, in ms. */
const RECONNECT_STABLE_MS = 30_000
/** A stream with nothing from it (the backend sends a keep-alive every 15 s) for this long when
 * the page comes back is taken for broken and followed again at once, in ms. */
const STALE_MS = 20_000
/** How long following a run again may take to answer before it's tried again, in ms. */
const OPEN_MS = 20_000
/** Refusals (401) in a row, over at least `REFUSED_FOR_MS`, after which a run isn't followed
 * again: the login is gone. A few quick ones only say a fresh token couldn't be had yet (e.g.
 * asking for one fails for a while after the tab comes back). */
const MAX_REFUSALS = 3
const REFUSED_FOR_MS = 60_000
/** Events of one return to the page within this long load the session once, in ms. */
const RETURN_DEBOUNCE_MS = 1_000
/** What a run that's followed again tells this soon after its stream opened is its state so far
 * (the call that waits, its subagents'), not news, in ms. */
const CATCH_UP_MS = 1_000

/** Opens a run's stream; aborting the signal drops the stream, not the run. */
export type StartRun = (stream: StreamOptions & { signal: AbortSignal }) => Promise<AsyncGenerator<RunEvent>>

/** A run followed here: how to drop its stream, and when it last heard from it. */
type Link = {
  abort: () => void
  heard: number
  /** Whether it's followed again when the stream breaks off: only once the run surely exists, so
   * a message that failed to send says so rather than look answered. */
  resumable: boolean
  /** Ends the wait before following again. */
  wake: () => void
  /** It waits before following again. */
  paused: boolean
  /** The stream was dropped to follow again at once: no wait. */
  hurry: boolean
  /** Until when (`Date.now()`) the stream tells the run's state so far rather than news: a stream
   * that follows a run that goes on starts with it. */
  catchUpUntil: number
}

/** The messages loaded of a session: its latest page, and the older pages loaded since. */
type Loaded = {
  session: number
  messages: Message[] | null
  error: string | null
  /** The session has older messages than the first one loaded. */
  hasMore: boolean
  /** An older page is being loaded. */
  loadingOlder: boolean
  /** Why loading the last older page failed. */
  olderError: string | null
  /** The newest message loaded from the API: every stored one from the first loaded up to it is
   * shown. A run's stream can skip some (dropped events, or a reconnect to a later run), so what
   * it adds doesn't move this, and catching up starts here rather than at the newest shown. */
  contiguousUpTo: number
}

const loadedPage = (session: number, page: MessagePage): Loaded => ({
  session,
  messages: page.messages,
  error: null,
  hasMore: page.has_more,
  loadingOlder: false,
  olderError: null,
  contiguousUpTo: newestId(page.messages),
})

/** How many messages a catch-up with what was stored since asks for at once: it loads all of them,
 * so that no gap is left. */
const CATCH_UP_PAGE = 500

/** How a run followed here ended, as far as its stream tells. */
export type RunEnd = {
  /** The session goes on with another run at once: its next queued message's, or one attached to
   * meanwhile. */
  next: boolean
  /** The run only compacted the session. */
  compactOnly: boolean
}

/** What the page around the hook hears about the runs it follows. */
export type RunCallbacks = {
  /** A message the user wrote is stored. */
  onUserMessage?: (session: number) => void
  /** How full the session's context is now. */
  onUsage?: (session: number, context: ContextSize) => void
  /** A run followed here is over. */
  onEnd?: (session: number, end: RunEnd) => void
  /** A run followed here started to wait for the user: one of its calls for an approval, or one of
   * its subagents' runs. Told once per wait (`key`, the same on every page), and only for what
   * changed while it was followed, not for what already waited when it was followed again. */
  onWait?: (session: number, key: string) => void
  /** The session's next queued message started a run, which is followed next. */
  onNext?: (session: number) => void
}

/**
 * A session's messages and its run, as a page shows them: loads the latest page of messages of the
 * session shown (older ones with `loadOlder`), follows its run while it goes on (also one started
 * elsewhere, or before a reload), and loads what's newer when the session changed elsewhere. Runs
 * of other sessions followed here go on when another one is shown; `runs` has them all.
 *
 * `running` and `updatedAt` are the session's, as the session list has them; `listedAt` when that
 * list was asked for (`Date.now()`), if it's known.
 */
export function useSessionRun(
  active: number | null,
  { running, updatedAt, listedAt }: { running: boolean; updatedAt: string | undefined; listedAt?: number },
  callbacks: RunCallbacks = {},
) {
  /** The messages of the session they were loaded for. */
  const [loaded, setLoaded] = useState<Loaded | null>(null)
  /** Runs followed here, by session: the reply so far, and how the last one ended. */
  const [runs, setRuns] = useState<Record<number, Live>>({})
  /** Sessions whose run is being followed, so it's followed once. */
  const following = useRef(new Map<number, Link>())
  /** When the last run followed here of each session stopped being followed, as `Date.now()`. */
  const ended = useRef(new Map<number, number>())
  /** Sessions whose next run (a queued message's) is followed once the one followed now ends. */
  const attachAfter = useRef(new Set<number>())
  /** The page around the hook is gone: streams that break off aren't followed again. */
  const gone = useRef(false)
  useEffect(() => {
    gone.current = false
    const links = following.current
    return () => {
      gone.current = true
      for (const link of links.values()) link.wake()
    }
  }, [])
  const heard = useRef(callbacks)
  useEffect(() => {
    heard.current = callbacks
  })
  /** The waits told with `onWait`, or already there when a run was followed again, by key. */
  const waits = useRef(new Set<string>())

  const current = active !== null && loaded?.session === active ? loaded : null
  const messages = active === null ? [] : (current?.messages ?? null)

  // Loads the messages of a session opened. Sending keeps `loaded` up to date, and a session
  // created here starts out loaded (empty, see `markLoaded`), so neither fetches.
  const loadedSession = loaded?.session
  useEffect(() => {
    if (active === null || active === loadedSession) return
    let cancelled = false
    api.messagePage(active).then(
      (page) => !cancelled && setLoaded(loadedPage(active, page)),
      (err: unknown) =>
        !cancelled &&
        setLoaded({
          session: active,
          messages: null,
          error: err instanceof Error ? err.message : String(err),
          hasMore: false,
          loadingOlder: false,
          olderError: null,
          contiguousUpTo: 0,
        }),
    )
    return () => {
      cancelled = true
    }
  }, [active, loadedSession])

  const updateRun = useCallback((session: number, change: (run: Live) => Live) => {
    setRuns((current) => ({ ...current, [session]: change(current[session] ?? IDLE) }))
  }, [])

  /** Adds a stored message to the session's, if they're the ones shown (and it isn't there yet). */
  const append = useCallback((session: number, message: Message) => {
    setLoaded((current) =>
      current?.session === session && current.messages && !current.messages.some((m) => m.id === message.id)
        ? { ...current, messages: [...current.messages, message] }
        : current,
    )
  }, [])

  /** The messages shown, for telling which ones a run knew about, and where the next older page
   * starts. Kept before the page's effects run, so they see what they rendered. */
  const shownMessages = useRef(loaded)
  useLayoutEffect(() => {
    shownMessages.current = loaded
  }, [loaded])

  /** Loads what the session stored after the newest message loaded from the API, if it's the one
   * shown: older pages already loaded stay, and so do messages a run added meanwhile. */
  const reload = useCallback((session: number) => {
    // Another session's loads when it's opened.
    if (shownMessages.current?.session !== session) return
    fetchNewer(session, catchUpFrom(shownMessages.current, session)).then(
      (fetched) => setLoaded((current) => (current?.session === session ? withNewer(current, fetched) : current)),
      () => {},
    )
  }, [])

  /** The older page being loaded, so that it's asked for once. */
  const olderRequest = useRef<{ session: number; before: number } | null>(null)
  /** Loads the page before the oldest message shown, if there is one. `beforeAdding` is called
   * right before the page is shown, which happens at once (the list keeps its place by what it
   * notes then). */
  const loadOlder = useCallback((beforeAdding?: () => void) => {
    const shown = shownMessages.current
    const first = shown?.messages?.[0]
    if (!shown || !first || !shown.hasMore) return
    const { session } = shown
    const before = first.id
    const asked = olderRequest.current
    if (asked?.session === session && asked.before === before) return
    olderRequest.current = { session, before }
    // Only onto the messages it was asked for: the session may have been loaded again meanwhile.
    const onto = (change: (current: Loaded) => Loaded) =>
      setLoaded((current) =>
        current?.session === session && current.messages?.[0]?.id === before ? change(current) : current,
      )
    onto((current) => ({ ...current, loadingOlder: true, olderError: null }))
    api
      .messagePage(session, { before })
      .then(
        (page) => {
          // Noted only when the page is shown: else nothing would put the note to use.
          const now = shownMessages.current
          if (now?.session === session && now.messages?.[0]?.id === before) beforeAdding?.()
          flushSync(() =>
            onto((current) => ({
              ...current,
              messages: mergeMessages(current.messages ?? [], page.messages),
              hasMore: page.has_more,
              loadingOlder: false,
              olderError: null,
            })),
          )
        },
        (err: unknown) =>
          onto((current) => ({
            ...current,
            loadingOlder: false,
            olderError: err instanceof Error ? err.message : String(err),
          })),
      )
      .finally(() => {
        const asked = olderRequest.current
        if (asked?.session === session && asked.before === before) olderRequest.current = null
      })
  }, [])

  /** Follows a run of the session to its end: the stored messages, and the reply as it comes. A
   * stream that breaks off or goes silent is followed again (from where the run is then) until the
   * run ends. `start` opens the first one; `attached` when it only follows a run that goes on,
   * rather than starting one (sending a message), so it may be tried again from the start; `again`
   * when following it here stopped before (e.g. it gave up) while the run went on. */
  const follow = useCallback(
    // Named, as the end of a run follows the next one with it.
    async function followRun(session: number, start: StartRun, attached = false, again = false) {
      if (following.current.has(session)) return
      const link: Link = {
        abort: () => {},
        heard: Date.now(),
        resumable: attached,
        wake: () => {},
        paused: false,
        hurry: false,
        catchUpUntil: 0,
      }
      following.current.set(session, link)
      const shown = shownMessages.current
      let newest = newestId(shown?.session === session ? (shown.messages ?? []) : [])
      // Picked up again: what was stored meanwhile loads, and an error the run ended with is the
      // session's, as after a stream that broke off.
      let reconnected = again
      /** Events other than `done` heard since the run was last followed again. */
      let heardSince = 0
      /** The run's end started the session's next queued message. */
      let next = false
      /** The run compacts the session, and hasn't gone on to answer. */
      let compactOnly = false
      /** Tells the page of a wait, unless it was told or seen already, or it's what a stream
       * followed again starts with. */
      const waited = (key: string) => {
        const known = waits.current.has(key)
        waits.current.add(key)
        if (!known && Date.now() >= link.catchUpUntil) heard.current.onWait?.(session, key)
      }
      let replyKey = nextReplyKey()
      /** Something of the reply shown was heard: a run followed from its middle first tells the
       * messages it stored before, which aren't that reply. */
      let replyHeard = false
      updateRun(session, () => ({ ...IDLE, running: true, replyKey }))

      /** The run's events, across the streams it's followed with. */
      async function* events(): AsyncGenerator<RunEvent> {
        let open = start
        let wait = RECONNECT_MIN_MS
        let refusals = 0
        let refusedSince = 0
        for (;;) {
          const controller = new AbortController()
          link.abort = () => controller.abort()
          let opened = 0
          // Following again mustn't hang on a request nothing answers (sending isn't cut short).
          const opening = link.resumable ? setTimeout(() => controller.abort(), OPEN_MS) : undefined
          try {
            const stream = await open({ signal: controller.signal, onActivity: () => (link.heard = Date.now()) })
            clearTimeout(opening)
            opened = link.heard = Date.now()
            link.catchUpUntil = attached || reconnected ? opened + CATCH_UP_MS : 0
            refusals = 0
            // The run surely exists now: following it again is safe.
            link.resumable = true
            if (reconnected) {
              replyHeard = false
              // The run tells the reply so far, its calls, its subagents and what waits again, from
              // where it is. It may be a later run: a subagent that ended before it isn't told of.
              updateRun(session, (run) => ({
                ...run,
                compacting: false,
                reply: [],
                results: NO_RESULTS,
                current: null,
                approval: null,
                subagents: NO_SUBAGENTS,
                reconnecting: false,
              }))
            }
            for await (const event of stream) {
              link.heard = Date.now()
              if (event.type !== 'done') heardSince++
              yield event
            }
            return
          } catch (err) {
            clearTimeout(opening)
            // A message that failed to send says so rather than look answered.
            if (!link.resumable || !isTransient(err) || gone.current) throw err
            if (err instanceof ApiError && err.status === 401) {
              if (refusals++ === 0) refusedSince = Date.now()
              if (refusals >= MAX_REFUSALS && Date.now() - refusedSince >= REFUSED_FOR_MS) throw err
            } else refusals = 0
            updateRun(session, (run) => ({ ...run, reconnecting: true }))
            if (opened && Date.now() - opened >= RECONNECT_STABLE_MS) wait = RECONNECT_MIN_MS
            if (link.hurry) link.hurry = false
            else {
              await pause(wait, link)
              wait = Math.min(wait * 2, RECONNECT_MAX_MS)
            }
            if (gone.current) throw err
            heardSince = 0
            open = (stream) => api.follow(session, stream)
            reconnected = true
          }
        }
      }

      try {
        for await (const event of events()) {
          if (event.type === 'compacting') {
            compactOnly = true
            updateRun(session, (run) => ({ ...run, compacting: true }))
          } else if (event.type === 'compacted') {
            compactOnly = false
            updateRun(session, (run) => ({ ...run, compacting: false, compactError: event.error }))
          } else if (event.type === 'message') {
            newest = Math.max(newest, event.message.id)
            if (event.message.role === 'assistant' && replyHeard) {
              const { id } = event.message
              const shown = shownMessages.current
              if (shown?.session !== session || !shown.messages?.some((message) => message.id === id))
                storedKeys.set(id, replyKey)
              replyKey = nextReplyKey()
              replyHeard = false
            }
            append(session, event.message)
            if (event.message.role === 'assistant') {
              // The reply is stored: it shows as a message now.
              const key = replyKey
              updateRun(session, (run) => ({ ...run, reply: [], replyKey: key }))
            } else {
              // Stored results are in the messages now.
              updateRun(session, (run) => ({ ...run, results: NO_RESULTS, current: null }))
              if (!isToolResults(event.message)) heard.current.onUserMessage?.(session)
            }
          } else if (event.type === 'text' || event.type === 'thinking' || event.type === 'tool_use') {
            replyHeard = true
            updateRun(session, (run) => ({ ...run, reply: addToReply(run.reply, event) }))
          } else if (event.type === 'approval') {
            waited(`${session}:call:${event.id}`)
            updateRun(session, (run) => ({ ...run, approval: { id: event.id, reason: event.reason } }))
          } else if (event.type === 'tool_start') {
            updateRun(session, (run) => ({ ...run, current: event.id }))
          } else if (event.type === 'tool_result') {
            const result: ToolResultBlock = {
              type: 'tool_result',
              tool_use_id: event.id,
              content: event.content,
              is_error: event.is_error,
            }
            updateRun(session, (run) => ({
              ...run,
              current: run.current === event.id ? null : run.current,
              results: { ...run.results, [event.id]: result },
            }))
          } else if (event.type === 'answered') {
            updateRun(session, (run) => (run.approval?.id === event.id ? { ...run, approval: null } : run))
          } else if (event.type === 'subagent') {
            const state: SubagentState = {
              id: event.id,
              status: event.status,
              tool_calls: event.tool_calls,
              activity: event.activity ?? null,
              heard_at: Date.now(),
            }
            // Each of its waits, told by how many calls it had made then: the same on every page.
            if (state.status === 'waiting_for_approval')
              waited(`${session}:subagent:${state.id}:${state.tool_calls}`)
            updateRun(session, (run) => {
              // An end heard again (e.g. after it was answered) keeps when it was first heard.
              const known = run.subagents[state.id]
              const kept = known && known.status === state.status ? { ...state, heard_at: known.heard_at } : state
              return { ...run, subagents: { ...run.subagents, [state.id]: kept } }
            })
          } else if (event.type === 'folded') {
            updateRun(session, (run) => ({ ...run, folded: event.number }))
          } else if (event.type === 'usage') {
            heard.current.onUsage?.(session, { used: event.used, window: event.window })
          } else if (event.type === 'error') {
            updateRun(session, (run) => ({ ...run, error: event.message }))
          } else if (event.type === 'next') {
            next = true
          }
        }
      } catch (err) {
        updateRun(session, (run) => ({ ...run, error: err instanceof Error ? err.message : String(err) }))
      } finally {
        following.current.delete(session)
        ended.current.set(session, Date.now())
        // What was stored while the stream was down, e.g. when the run ended meanwhile.
        if (reconnected) reload(session)
        // A run that failed while the stream was down tells just `done` when followed again: its
        // error is the session's.
        if (reconnected && heardSince === 0 && !gone.current) {
          api.sessions().then(
            (sessions) => {
              const ended = sessions.find((s) => s.id === session)
              const error = ended?.last_end === 'error' ? ended.last_error : null
              if (error) updateRun(session, (run) => (run.running || run.error ? run : { ...run, error }))
            },
            () => {},
          )
        }
        // What failed stays known, for how its error is shown, until a later run adds messages.
        updateRun(session, (run) => ({
          ...IDLE,
          error: run.error,
          compacting: run.error !== null && run.compacting,
          compactError: run.compactError,
          subagents: run.subagents,
          newest,
        }))
        // Always asked, so a run attached to meanwhile isn't followed after a later one.
        const attachedMeanwhile = attachAfter.current.delete(session)
        heard.current.onEnd?.(session, { next: (next || attachedMeanwhile) && !gone.current, compactOnly })
        if ((next || attachedMeanwhile) && !gone.current) {
          if (next) heard.current.onNext?.(session)
          // The queued message is stored with its run's start: it shows, and its run is followed.
          reload(session)
          void followRun(session, (stream) => api.follow(session, stream), true, true)
        }
      }
    },
    [append, updateRun, reload],
  )

  /** Follows the session's run that a queued message started, from where it is, with what it
   * stored before (the message). One still followed is followed to its end first. */
  const attach = useCallback(
    (session: number) => {
      if (following.current.has(session)) {
        attachAfter.current.add(session)
        return
      }
      reload(session)
      void follow(session, (stream) => api.follow(session, stream), true, true)
    },
    [follow, reload],
  )

  // A session opened while its run goes on (started elsewhere, or before the page was reloaded)
  // follows it from where it is.
  useEffect(() => {
    if (active !== null && running) void follow(active, (stream) => api.follow(active, stream), true)
  }, [active, running, follow])

  // Following the run here stopped (it gave up, e.g. on refusals through a long token outage, or a
  // send's answer broke off), but a session list asked for since then says it goes on: follow it
  // again, so it doesn't stay shown as failed with no Stop.
  useEffect(() => {
    if (active === null || !running || listedAt === undefined || following.current.has(active)) return
    const endedAt = ended.current.get(active)
    if (endedAt === undefined || listedAt <= endedAt) return
    void follow(active, (stream) => api.follow(active, stream), true, true)
  }, [active, running, listedAt, follow])

  // The session list says the run is over, and its stream hasn't told anything since before the
  // list was asked for: the stream went silent (e.g. a tunnel dropped it without closing it).
  // Following it again at once tells `done`, rather than when its watchdog notices.
  useEffect(() => {
    if (active === null || running || listedAt === undefined) return
    const link = following.current.get(active)
    if (!link?.resumable || link.heard >= listedAt) return
    if (link.paused) link.wake()
    else {
      link.heard = Date.now()
      link.hurry = true
      link.abort()
    }
  }, [active, running, listedAt])

  // Back from the background, or online again: streams that went quiet meanwhile (a suspended
  // tab's connection is cut, or its fetch just stops) are followed again at once rather than when
  // their watchdog notices, waits for another try end, and the session shown loads again.
  const shownRun = useRef({ active, running })
  useEffect(() => {
    shownRun.current = { active, running }
  })
  useEffect(() => {
    // One return often comes as several events (shown, online): the session loads once.
    let loadedAt = 0
    const onReturn = (event: Event) => {
      if (event.type === 'visibilitychange' && document.visibilityState !== 'visible') return
      if (event.type === 'pageshow' && !(event as PageTransitionEvent).persisted) return
      for (const link of following.current.values()) {
        if (link.paused) link.wake()
        else if (link.resumable && Date.now() - link.heard >= STALE_MS) {
          // Counts as heard, so another event of the same return leaves the new try alone.
          link.heard = Date.now()
          link.hurry = true
          link.abort()
        }
      }
      const { active, running } = shownRun.current
      if (active === null || Date.now() - loadedAt < RETURN_DEBOUNCE_MS) return
      loadedAt = Date.now()
      reload(active)
      if (running) void follow(active, (stream) => api.follow(active, stream), true)
    }
    document.addEventListener('visibilitychange', onReturn)
    window.addEventListener('pageshow', onReturn)
    window.addEventListener('online', onReturn)
    return () => {
      document.removeEventListener('visibilitychange', onReturn)
      window.removeEventListener('pageshow', onReturn)
      window.removeEventListener('online', onReturn)
    }
  }, [follow, reload])

  // A session open here that changed elsewhere loads what's new, e.g. for a package's message
  // whose run was over before the list could show it running. A run followed meanwhile appends to
  // them, so both are kept.
  const seenUpdate = useRef<{ session: number; at: string } | null>(null)
  useEffect(() => {
    if (active === null || updatedAt === undefined || loadedSession !== active) return
    const seen = seenUpdate.current
    seenUpdate.current = { session: active, at: updatedAt }
    if (seen?.session !== active || seen.at === updatedAt) return
    let cancelled = false
    fetchNewer(active, catchUpFrom(shownMessages.current, active)).then(
      (fetched) =>
        !cancelled &&
        setLoaded((current) =>
          current?.session === active && current.messages ? withNewer(current, fetched) : current,
        ),
      () => {},
    )
    return () => {
      cancelled = true
    }
  }, [active, updatedAt, loadedSession])

  /** Shows these messages for the session without loading them, e.g. none for one just created. */
  const markLoaded = useCallback((session: number, messages: Message[]) => {
    setLoaded(loadedPage(session, { messages, has_more: false }))
  }, [])

  const run = active === null ? null : (runs[active] ?? null)
  // A failed run's error is out of date once a newer message is there: a later run, e.g. a package's
  // started while this page was elsewhere or before it could follow it, answered since.
  const outdated = !!run && !run.running && (messages ?? []).some((message) => message.id > run.newest)

  return {
    messages,
    error: current?.error ?? null,
    /** Older messages than the first one in `messages` can be loaded with `loadOlder`. */
    hasMore: current?.hasMore ?? false,
    loadingOlder: current?.loadingOlder ?? false,
    olderError: current?.olderError ?? null,
    loadOlder,
    run,
    runs,
    outdated,
    follow,
    attach,
    markLoaded,
  }
}

/** Where catching up with what the session stored starts: after the newest message loaded from the
 * API (not the newest shown, see `contiguousUpTo`); null when none are loaded. */
function catchUpFrom(shown: Loaded | null, session: number): number | null {
  return shown?.session === session && shown.messages ? shown.contiguousUpTo : null
}

/** What was stored after `newest`: `messages`, all of them. Nothing loaded yet (`newest` null): the
 * latest page, with `hasMore`. */
type Newer = { messages: Message[]; hasMore?: boolean }

/** Every message stored in the session after `newest`, paged back from the newest, so that no gap
 * is left between them and the ones loaded; with nothing loaded, its latest page. */
async function fetchNewer(session: number, newest: number | null): Promise<Newer> {
  if (newest === null) {
    const page = await api.messagePage(session)
    return { messages: page.messages, hasMore: page.has_more }
  }
  let page = await api.messagePage(session, { after: newest, limit: CATCH_UP_PAGE })
  const messages = page.messages
  while (page.has_more && messages.length > 0) {
    page = await api.messagePage(session, { after: newest, before: messages[0].id, limit: CATCH_UP_PAGE })
    messages.unshift(...page.messages)
  }
  return { messages }
}

/** The messages shown with the newer ones fetched. A latest page fetched for none shown tells
 * whether there are older ones, unless a run's messages came before it meanwhile. */
function withNewer(current: Loaded, fetched: Newer): Loaded {
  const messages = current.messages ? mergeMessages(current.messages, fetched.messages) : fetched.messages
  const first = fetched.messages[0]
  const hasMore =
    fetched.hasMore !== undefined && (first === undefined || messages[0]?.id === first.id)
      ? fetched.hasMore
      : current.hasMore
  // The fetched messages follow on from what was loaded, or are the latest page: either way every
  // stored one up to their newest is there now.
  const contiguousUpTo = Math.max(current.contiguousUpTo, newestId(fetched.messages))
  return { ...current, messages, error: null, hasMore, contiguousUpTo }
}

/** The messages of both lists, once each, in the order they were stored. */
function mergeMessages(shown: Message[], fetched: Message[]): Message[] {
  const known = new Set(fetched.map((message) => message.id))
  return [...fetched, ...shown.filter((message) => !known.has(message.id))].sort((a, b) => a.id - b.id)
}

const newestId = (messages: Message[]) => messages.reduce((newest, message) => Math.max(newest, message.id), 0)

/** Waits `ms`, or until the link is woken. */
function pause(ms: number, link: Link): Promise<void> {
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer)
      link.wake = () => {}
      link.paused = false
      resolve()
    }
    const timer = setTimeout(done, ms)
    link.wake = done
    link.paused = true
  })
}
