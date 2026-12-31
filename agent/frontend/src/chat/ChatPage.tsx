import { MODAL_FRAME_NAME } from '@brxsys/client'
import { Banner, Button, EmptyState, IconButton, Modal, cx, useToast } from '@brxsys/ui-kit'
import {
  Bookmark,
  BookmarkCheck,
  ChevronDown,
  ExternalLink,
  MessageSquare,
  MessageSquareX,
  PanelLeft,
  Plug,
  Trash2,
} from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useId, useRef, useState } from 'react'
import {
  api,
  ApiError,
  ConnectionLost,
  type Approvals,
  type ContentBlock,
  type ContextSize,
  type FileBlock,
  type Folder,
  type ModelChoice,
  type Provider,
  type Queued,
  type Session,
  type Tier,
} from '../api'
import { parseCommand } from './commands'
import type { Sent } from '../voice/conversation'
import { canRecognize } from '../voice/recognition'
import { VoicePanel } from '../voice/VoicePanel'
import { Conversation, type DraftStore } from './Conversation'
import { Dropdown } from './Dropdown'
import { ModelPicker, TierPicker } from './ModelPicker'
import {
  APPROVALS_LABELS,
  isAutoModel,
  rememberChoice,
  resolveChoice,
  sameChoice,
  sessionChoice,
} from './models'
import { SessionTree, type Item } from './SessionTree'
import { announceSession } from './presence'
import { playSound, unlockSoundsOnGesture } from './sounds'
import { SubagentPanel } from './SubagentPanel'
import { isOver, liveState, type SubagentsInfo } from './subagentState'
import { formatExpiry, useNow } from './time'
import { NO_RESULTS, useSessionRun } from './useSessionRun'
import { useFolds } from './useFolds'
import { useUis } from './useUis'
import './chat.css'

const COLLAPSED_KEY = 'agent.collapsed-folders'
/** The session open last on the full page in this browser, opened again when it opens without one. */
const LAST_SESSION_KEY = 'agent.last-session'
/** How often the providers are asked again, so one that's installed, signed in or gone shows up. */
const PROVIDERS_REFRESH_MS = 10_000
/** How often the sessions are asked again, so runs elsewhere and calls waiting there show up. */
const SESSIONS_REFRESH_MS = 5_000
/** How long the events of one return to the page (shown, online, pageshow) are waited for before
 * the lists are asked again, once, in ms. */
const RETURN_SETTLE_MS = 300
const MAX_TITLE = 60
/** What a session made for the voice panel is called until its first prompt names it (the backend
 * knows it by this, see `voice.rs`). */
const VOICE_TITLE = 'Voice session'
/** What `panel` shows when it isn't a subagent. */
const VOICE = 'voice'
const NO_VOICE =
  'Voice needs a speech-to-text model chosen in the settings, or a browser with speech recognition, such as Chrome, Edge or Safari'
/** Under the kit's tablet breakpoint the sessions tree is a drawer (see chat.css). */
const DRAWER_MEDIA = '(width < 960px)'

/** The chat page; `embed` makes it the page of the one session in the hash (`/embed#<id>`), for
 * another package's page to embed: the same conversation, without the sessions tree, and it neither
 * starts sessions nor changes the one the full page opens again. */
export function ChatPage({ embed = false }: { embed?: boolean }) {
  const toast = useToast()
  const [folders, setFolders] = useState<Folder[] | null>(null)
  const [sessions, setSessions] = useState<Session[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [start] = useState(() => startSession(embed))
  const [selected, setSelected] = useState<number | null>(start.id)
  const [pending, setPending] = useState<{ session: number | null; text: string; files: FileBlock[] } | null>(null)
  /** What each session's queue holds, as last asked (see `queue.rs`). */
  const [queues, setQueues] = useState<Record<number, Queued[]>>({})
  const [collapsed, setCollapsed] = useState<Set<number>>(readCollapsed)
  const [deleting, setDeleting] = useState<Session | null>(null)
  /** The providers that can answer, or null while they're asked. Kept when asking again fails. */
  const [providers, setProviders] = useState<Provider[] | null>(null)
  /** Asking for the providers failed before any answer came: they're asked again. */
  const [providersFailed, setProvidersFailed] = useState(false)
  /** The last time the sessions were asked, the backend couldn't be reached. */
  const [unreachable, setUnreachable] = useState(false)
  /** When the sessions shown were asked for, as `Date.now()`. */
  const [listedAt, setListedAt] = useState<number | undefined>(undefined)
  /** The model chosen for the next new session, before it exists. */
  const [draft, setDraft] = useState<ModelChoice | null>(null)
  /** The settings' default model, which new sessions start with unless one is chosen for them. */
  const [defaultModel, setDefaultModel] = useState<ModelChoice | null>(null)
  /** The approvals of the next new session: every one starts at normal. */
  const [draftApprovals, setDraftApprovals] = useState<Approvals>('normal')
  /** The settings' default for working in branches, and what's chosen for the next new session, if
   * anything is. */
  const [defaultBranches, setDefaultBranches] = useState(false)
  const [draftBranches, setDraftBranches] = useState<boolean | undefined>(undefined)
  const [drawerOpen, setDrawerOpen] = useState(false)
  /** Whether the open drawer has a history entry of its own, which the browser's Back removes. */
  const drawerEntry = useRef(false)
  /** What to do once the drawer's entry is gone, e.g. open the session picked in it. */
  const afterDrawer = useRef<(() => void) | null>(null)
  /** Back was asked for and hasn't happened yet: asking again (a double tap) would leave the page. */
  const drawerClosing = useRef(false)
  const drawerButton = useRef<HTMLButtonElement>(null)
  const drawerId = useId()
  /** What's shown beside a session's conversation: one of its subagents, or the voice panel. */
  const [panel, setPanel] = useState<{ parent: number; id: number | typeof VOICE } | null>(null)
  /** Like the drawer's: on narrow frames the panel is over the conversation, and Back closes it. */
  const panelEntry = useRef(false)
  const afterPanel = useRef<(() => void) | null>(null)
  const panelClosing = useRef(false)
  const now = useNow()

  const fail = useCallback(
    (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) }),
    [toast],
  )

  const select = useCallback((id: number | null) => {
    setSelected(id)
    // Replaced, not pushed: the shell's back button shouldn't step through sessions.
    history.replaceState(null, '', id === null ? location.pathname : `#${id}`)
  }, [])

  const openDrawer = () => {
    if (drawerEntry.current) return
    // An entry of its own, so the Back button closes the drawer rather than leaving the page.
    history.pushState(history.state, '', location.href)
    drawerEntry.current = true
    setDrawerOpen(true)
  }

  /** Closes the drawer, then runs `then`. With its history entry, that's once Back has removed it:
   * changing the URL before would change the entry that's going away. */
  const closeDrawer = useCallback((then?: () => void) => {
    if (drawerEntry.current) {
      afterDrawer.current = then ?? null
      if (!drawerClosing.current) {
        drawerClosing.current = true
        history.back()
      }
      return
    }
    setDrawerOpen(false)
    then?.()
  }, [])

  /** Shows a subagent of the session shown (or the voice panel) beside it, or over it on narrow
   * frames. */
  const openPanel = useCallback((parent: number, id: number | typeof VOICE) => {
    setPanel({ parent, id })
    if (panelEntry.current || !window.matchMedia(DRAWER_MEDIA).matches) return
    history.pushState(history.state, '', location.href)
    panelEntry.current = true
  }, [])

  /** Closes the panel, then runs `then`: with its history entry, once Back has removed it. */
  const closePanel = useCallback((then?: () => void) => {
    if (panelEntry.current) {
      afterPanel.current = then ?? null
      if (!panelClosing.current) {
        panelClosing.current = true
        history.back()
      }
      return
    }
    setPanel(null)
    then?.()
  }, [])

  useEffect(() => {
    const onPopState = () => {
      if (!drawerEntry.current) {
        if (!panelEntry.current) return
        panelEntry.current = false
        panelClosing.current = false
        setPanel(null)
        const then = afterPanel.current
        afterPanel.current = null
        then?.()
        return
      }
      drawerEntry.current = false
      drawerClosing.current = false
      setDrawerOpen(false)
      // The delete confirmation opened from the drawer's menu goes with it, like the tree's own menus.
      setDeleting(null)
      const then = afterDrawer.current
      afterDrawer.current = null
      then?.()
    }
    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [])

  useEffect(() => {
    if (!drawerOpen) return
    document.getElementById(drawerId)?.focus()
    // Escape closes it, unless it's for a field or a dialog in it (renaming, a menu).
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      if (event.target instanceof Element && event.target.closest('input, textarea, dialog')) return
      closeDrawer(() => drawerButton.current?.focus())
    }
    // A frame grown past the breakpoint shows the tree beside the conversation instead.
    const media = window.matchMedia(DRAWER_MEDIA)
    const onMedia = () => !media.matches && closeDrawer()
    document.addEventListener('keydown', onKeyDown)
    media.addEventListener('change', onMedia)
    return () => {
      document.removeEventListener('keydown', onKeyDown)
      media.removeEventListener('change', onMedia)
    }
  }, [drawerOpen, drawerId, closeDrawer])

  // Escape closes the panel, unless it's for a field, a dialog or a menu.
  const panelOpen = panel !== null
  useEffect(() => {
    if (!panelOpen) return
    const onKeyDown = (event: KeyboardEvent) => {
      // The drawer is over the voice panel's sheet: it closes first.
      if (event.key !== 'Escape' || event.defaultPrevented || drawerEntry.current) return
      if (event.target instanceof Element && event.target.closest('input, textarea, dialog, [role="menu"]')) return
      closePanel()
    }
    // A frame narrowed past the breakpoint shows it over the conversation: Back closes it from then on.
    const media = window.matchMedia(DRAWER_MEDIA)
    const onMedia = () => {
      if (!media.matches || panelEntry.current) return
      history.pushState(history.state, '', location.href)
      panelEntry.current = true
    }
    document.addEventListener('keydown', onKeyDown)
    media.addEventListener('change', onMedia)
    return () => {
      document.removeEventListener('keydown', onKeyDown)
      media.removeEventListener('change', onMedia)
    }
  }, [panelOpen, closePanel])

  // The session follows the hash when something else changes it: the shell, sent to
  // `/pages/<agent>/#<id>` (e.g. by a notification) while the page is open, or the browser.
  useEffect(() => {
    const onHashChange = () => {
      // The drawer's or the panel's history entry is the one the hash changed in, if they had one:
      // going back from it now would go back to the session before. They just close.
      drawerEntry.current = false
      drawerClosing.current = false
      afterDrawer.current = null
      setDrawerOpen(false)
      panelEntry.current = false
      panelClosing.current = false
      afterPanel.current = null
      setPanel(null)
      setSelected(readSelected())
    }
    window.addEventListener('hashchange', onHashChange)
    return () => window.removeEventListener('hashchange', onHashChange)
  }, [])

  useEffect(() => {
    Promise.all([api.folders(), api.sessions()]).then(
      ([folders, sessions]) => {
        setFolders(sortFolders(folders))
        setSessions(sessions)
      },
      (err: unknown) => setLoadError(err instanceof Error ? err.message : String(err)),
    )
  }, [])

  const refreshQueue = useCallback(
    (session: number) =>
      api.queue(session).then(
        (items) => setQueues((current) => ({ ...current, [session]: items })),
        () => {},
      ),
    [],
  )

  const refreshSessions = useCallback(() => {
    const asked = Date.now()
    return api.sessions().then(
      (list): Session[] | null => {
        setSessions(sortSessions(list))
        setListedAt(asked)
        setUnreachable(false)
        return list
      },
      // Only no answer, or a proxy or tunnel in between failing, says the connection is down; the
      // backend's own errors don't.
      (err: unknown) => {
        setUnreachable(cutOff(err))
        return null
      },
    )
  }, [])

  // The sessions and the providers are asked again every few seconds, and at once when the page
  // comes back from the background or online.
  useEffect(() => {
    let cancelled = false
    const refreshProviders = () =>
      Promise.all([
        api.providers().then(
          (list) => {
            if (cancelled) return
            setProviders(list)
            setProvidersFailed(false)
          },
          // The list known stays: a failed request says nothing about which providers there are.
          () => !cancelled && setProvidersFailed(true),
        ),
        // The default model is asked along with them, so a changed one shows without a reload. A
        // failed request keeps the one known.
        api.settings().then(
          (settings) => {
            if (cancelled) return
            setDefaultModel((current) => (sameChoice(current, settings.default_model) ? current : settings.default_model))
            setDefaultBranches(settings.work_in_branches)
          },
          () => {},
        ),
      ])
    void refreshProviders()
    const sessionsTimer = window.setInterval(() => void refreshSessions(), SESSIONS_REFRESH_MS)
    const providersTimer = window.setInterval(() => void refreshProviders(), PROVIDERS_REFRESH_MS)
    // One return often comes as several events (shown, online, pageshow): asked once, after the last.
    let returning: number | undefined
    const onReturn = (event: Event) => {
      if (event.type === 'visibilitychange' && document.visibilityState !== 'visible') return
      if (event.type === 'pageshow' && !(event as PageTransitionEvent).persisted) return
      window.clearTimeout(returning)
      returning = window.setTimeout(() => {
        void refreshSessions()
        void refreshProviders()
      }, RETURN_SETTLE_MS)
    }
    document.addEventListener('visibilitychange', onReturn)
    window.addEventListener('pageshow', onReturn)
    window.addEventListener('online', onReturn)
    return () => {
      cancelled = true
      window.clearTimeout(returning)
      window.clearInterval(sessionsTimer)
      window.clearInterval(providersTimer)
      document.removeEventListener('visibilitychange', onReturn)
      window.removeEventListener('pageshow', onReturn)
      window.removeEventListener('online', onReturn)
    }
  }, [refreshSessions])

  // A selected session the list doesn't have may be new (a script's, opened from its notification
  // before the list was asked again): the list is asked again once. Still not there (deleted, a
  // stale link, another user's), the page says so; meanwhile it waits. The one opened because it was
  // open last time (see `startSession`) gives way to a new session instead, without saying so.
  const missing = !!sessions && selected !== null && !sessions.some((session) => session.id === selected)
  /** The missing session the list was asked again for, once it answered. */
  const [checked, setChecked] = useState<number | null>(null)
  useEffect(() => {
    if (!missing || selected === null) return
    let cancelled = false
    void refreshSessions().then((list) => {
      if (cancelled) return
      if (start.remembered && selected === start.id && !list?.some((session) => session.id === selected)) select(null)
      else setChecked(selected)
    })
    return () => {
      cancelled = true
    }
  }, [missing, selected, refreshSessions, start, select])
  const notFound = missing && checked === selected
  // What's selected is opened again next time, a new session (null) included. Not in a modal or
  // embedded: one shown there (e.g. a kanban step's) isn't the user's open chat. One that isn't there
  // is forgotten.
  useEffect(() => {
    if (!IN_MODAL && !embed) writeLastSession(notFound ? null : selected)
  }, [selected, notFound, embed])
  const active = missing ? null : selected
  const activeSession = sessions?.find((session) => session.id === active)
  /** Sessions whose run the user stopped here, until it ends: its end plays no sound. */
  const stopping = useRef(new Set<number>())
  const showContext = (session: number, context: ContextSize) =>
    setSessions((current) => current && current.map((s) => (s.id === session ? { ...s, context } : s)))
  const {
    messages,
    error: loadMessagesError,
    hasMore,
    loadingOlder,
    olderError,
    loadOlder,
    run: activeRun,
    runs,
    outdated,
    follow,
    attach,
    markLoaded,
  } = useSessionRun(
    active,
    { running: activeSession?.running ?? false, updatedAt: activeSession?.updated_at, listedAt },
    {
      onUserMessage: () => setPending(null),
      // Shown at once; the list says the same once it's asked again.
      onUsage: showContext,
      onEnd: (session, end) => {
        setPending((current) => (current?.session === session ? null : current))
        const stoppedHere = stopping.current.delete(session)
        // Its activity time and running mark changed, and so may its subagents'.
        const listed = refreshSessions()
        // It's the user's turn again: a chime, unless the run was stopped, only compacted, or the
        // session goes on with its queue. The list tells whether it was stopped (here or anywhere
        // else), and when it ended, which every page following it agrees on.
        if (!stoppedHere && !end.next && !end.compactOnly)
          void listed.then((list) => {
            const ended = list?.find((s) => s.id === session)
            if (!ended || ended.running || ended.last_end === 'stopped') return
            void playSound('done', session, `${session}:${ended.last_end ?? ''}:${ended.last_end_at ?? ''}`)
          })
        // Its end sent the next queued message on, or left the queue to the user.
        void refreshQueue(session)
      },
      onWait: (session, key) => void playSound('approval', session, key),
    },
  )
  // Audio can play once the page had a gesture: the first click or key press unlocks it.
  useEffect(() => unlockSoundsOnGesture(), [])

  // The queue of the session shown loads when it's opened, and again with each look at the
  // sessions, so what another page or device queued (or sent) shows.
  useEffect(() => {
    if (active !== null) void refreshQueue(active)
  }, [active, listedAt, refreshQueue])
  const queued = active === null ? NO_QUEUE : (queues[active] ?? NO_QUEUE)

  /** What the user writes is kept for the session (or for the next new one), for any device. */
  const draftStore: DraftStore = {
    load: () => api.draft(active).then((draft) => draft.text),
    save: (text) => api.saveDraft(active, text),
  }

  /** Whether the session shown has a run: what's sent then waits in its queue. */
  const activeBusy =
    active !== null && (activeRun ? activeRun.running : (activeSession?.running ?? false))

  /** Queues a message (or a compaction) for when the run ends. */
  const enqueue = (kind: Queued['kind'], text: string, files: FileBlock[] = []): boolean => {
    if (!choice || active === null) return false
    const id = active
    const ids = files.map((file) => file.file_id)
    api.enqueue(id, kind, text, choice, ids).then(({ item, sent }) => {
      setQueues((current) => ({
        ...current,
        [id]: [...(current[id] ?? []).filter((queued) => queued.id !== item.id), item],
      }))
      // The run ended before it was queued: the queue went on at once.
      if (sent) {
        attach(id)
        void refreshQueue(id)
      }
    }, fail)
    return true
  }

  const sendQueuedNow = (item: number) => {
    if (active === null) return
    const id = active
    setQueues((current) => ({ ...current, [id]: (current[id] ?? []).filter((queued) => queued.id !== item) }))
    api.sendQueuedNow(id, item).then(
      () => attach(id),
      (err: unknown) => {
        fail(err)
        void refreshQueue(id)
      },
    )
  }

  const removeQueued = (item: number) => {
    if (active === null) return
    const id = active
    setQueues((current) => ({ ...current, [id]: (current[id] ?? []).filter((queued) => queued.id !== item) }))
    api.dequeue(id, item).then(
      () => {},
      (err: unknown) => {
        // Sent on meanwhile: it's gone either way.
        if (!(err instanceof ApiError && err.status === 404)) fail(err)
        void refreshQueue(id)
      },
    )
  }

  // The packages' UIs in the session's replies. An answer is sent as the user's message: its run is
  // followed, or it waits in the queue.
  const uis = useUis(active, { updatedAt: activeSession?.updated_at, running: activeBusy }, async (id, ui, result) => {
    const { sent } = await api.answerUi(id, ui, result)
    if (sent) attach(id)
    void refreshQueue(id)
    void refreshSessions()
  })

  // The folded parts of the session's work.
  const folds = useFolds(
    active,
    { updatedAt: activeSession?.updated_at, running: activeBusy, folded: activeRun?.folded ?? null },
    showContext,
  )

  // The session's model, or what it falls back to among the providers there are now.
  const choice =
    providers &&
    (active === null
      ? resolveChoice(providers, draft, defaultModel)
      : resolveChoice(providers, sessionChoice(activeSession)))

  const choose = (next: ModelChoice) => {
    rememberChoice(next)
    if (active === null || !activeSession) {
      setDraft(next)
      return
    }
    updateSession({ ...activeSession, ...next })
    api.updateSession(active, next).then(updateSession, fail)
  }

  const approvals = active === null ? draftApprovals : (activeSession?.approvals ?? 'normal')
  const chooseApprovals = (next: Approvals) => {
    if (active === null || !activeSession) {
      setDraftApprovals(next)
      return
    }
    updateSession({ ...activeSession, approvals: next })
    api.updateSession(active, { approvals: next }).then(updateSession, fail)
  }

  const inBranches = active === null ? (draftBranches ?? defaultBranches) : (activeSession?.work_in_branches ?? false)
  const chooseBranches = (next: boolean) => {
    if (active === null || !activeSession) {
      setDraftBranches(next)
      return
    }
    updateSession({ ...activeSession, work_in_branches: next })
    api.updateSession(active, { work_in_branches: next }).then(updateSession, fail)
  }

  /** Chooses the tier of the next request, for a session on an auto model. */
  const chooseTier = (next: Tier | null) => {
    if (active === null || !activeSession) return
    updateSession({ ...activeSession, next_phase: next })
    api.setPhase(active, next).catch(fail)
  }

  const updateSession = (session: Session) =>
    setSessions((current) => sortSessions((current ?? []).map((s) => (s.id === session.id ? session : s))))

  /** Sends a message with its files, or runs the command it is; false when it can't, keeping it
   * in the composer. */
  const submit = (text: string, files: FileBlock[]): boolean => {
    const parsed = files.length > 0 ? null : parseCommand(text)
    // While a call waits for approval, a message answers it rather than waiting its turn.
    const answering = active !== null && !!runs[active]?.running && !!runs[active]?.approval
    if (!parsed) {
      if (answering && files.length > 0) {
        fail('Files can’t go with an answer to a call: approve or decline it first')
        return false
      }
      if (activeBusy && !answering) return enqueue('message', text, files)
      void send(text, files)
      return true
    }
    switch (parsed.command.name) {
      case 'compact':
        return compact(parsed.args)
    }
  }

  /** Starts compacting the session, with what the summary should focus on. */
  const compact = (instructions: string): boolean => {
    if (!choice) return false
    // After the reply on the way, in its turn: what there is to compact is known then.
    if (activeBusy) return enqueue('compact', instructions)
    const said = (messages ?? []).filter((message) => !message.content.some(isCompaction))
    if (active === null || messages === null || said.length === 0 || messages.at(-1)?.content.some(isCompaction)) {
      fail('There’s nothing to compact yet')
      return false
    }
    const id = active
    void follow(id, (stream) => api.compact(id, instructions, choice, stream))
    return true
  }

  const send = async (text: string, files: FileBlock[]) => {
    if (!choice) return
    // While a call waits for approval, a message declines it and says what to do instead.
    const waitingCall = active === null ? null : runs[active]?.approval
    if (active !== null && waitingCall) {
      setPending({ session: active, text, files: [] })
      api.approve(active, waitingCall.id, false, text).catch((err: unknown) => {
        fail(err)
        setPending(null)
      })
      return
    }
    let session = active
    setPending({ session, text, files })
    try {
      if (session === null) {
        const title = titleFrom(text) || titleFrom(files[0]?.filename ?? '') || 'Attached files'
        const created = await api.createSession(title, null, choice, draftApprovals, draftBranches)
        setDraftApprovals('normal')
        setDraftBranches(undefined)
        // A model picked for this new session was for it alone: the next starts from the default again.
        setDraft(null)
        markLoaded(created.id, [])
        setSessions((current) => sortSessions([created, ...(current ?? [])]))
        session = created.id
        select(session)
        setPending({ session, text, files })
      }
      const id = session
      const ids = files.map((file) => file.file_id)
      await follow(id, (stream) => api.send(id, text, ids, choice, stream))
    } catch (err) {
      fail(err)
      setPending(null)
    }
  }

  /** The voice panel is beside the session shown. */
  const voiceOpen = panel?.id === VOICE && panel.parent === active && !!activeSession
  /** The settings choose a speech-to-text provider. Only asked where the browser can't do it. */
  const [voiceProvider, setVoiceProvider] = useState(false)
  useEffect(() => {
    if (canRecognize()) return
    let current = true
    api.voice.recognizer().then(
      (chosen) => current && setVoiceProvider(chosen !== null),
      () => {},
    )
    return () => {
      current = false
    }
  }, [])
  const canTalk = canRecognize() || voiceProvider
  /** A session is being made for the voice panel. */
  const makingVoice = useRef(false)
  /** Opens or closes the voice panel. It needs a session to be kept beside: a new one is made,
   * with what the user had typed. */
  const toggleVoice = async (typed: string, files: number) => {
    if (!canTalk) {
      // It may have been chosen since.
      const chosen = await api.voice.recognizer().catch(() => null)
      if (!chosen) return fail(NO_VOICE)
      setVoiceProvider(true)
    }
    if (voiceOpen) return closePanel()
    if (active !== null) return openPanel(active, VOICE)
    if (!choice || makingVoice.current) return
    if (files > 0) return fail('Send or remove the attached files first')
    makingVoice.current = true
    try {
      const created = await api.createSession(VOICE_TITLE, null, choice, draftApprovals, draftBranches)
      if (typed) {
        await api.saveDraft(created.id, typed)
        await api.saveDraft(null, '')
      }
      setDraftApprovals('normal')
      setDraftBranches(undefined)
      setDraft(null)
      markLoaded(created.id, [])
      setSessions((current) => sortSessions([created, ...(current ?? [])]))
      select(created.id)
      openPanel(created.id, VOICE)
    } catch (err) {
      fail(err)
    } finally {
      makingVoice.current = false
    }
  }

  /** The voice panel sent its draft to the session: its run is followed, or it waits in the queue. */
  const voiceSent = (id: number, sent: Sent) => {
    if (!sent || sent.sent) attach(id)
    void refreshQueue(id)
    void refreshSessions()
  }

  const stop = () => {
    if (active === null) return
    const id = active
    stopping.current.add(id)
    api.stop(id).catch((err: unknown) => {
      stopping.current.delete(id)
      fail(err)
    })
  }

  const answer = (call: string, approve: boolean) => {
    if (active !== null) api.approve(active, call, approve).catch(fail)
  }

  const busy = new Set([
    ...(sessions ?? []).filter((session) => session.running).map((session) => session.id),
    ...Object.entries(runs)
      .filter(([, run]) => run.running)
      .map(([id]) => Number(id)),
  ])
  // A run followed here knows best; the list may be a few seconds old.
  const waiting = new Set(
    (sessions ?? [])
      .filter((session) => (runs[session.id]?.running ? runs[session.id].approval : session.waiting))
      .map((session) => session.id),
  )

  // A subagent the run tells of that the list doesn't have yet: it was just started.
  const unlisted =
    !!sessions && Object.keys(activeRun?.subagents ?? {}).some((id) => !sessions.some((s) => s.id === Number(id)))
  useEffect(() => {
    if (unlisted) void refreshSessions()
  }, [unlisted, refreshSessions])
  // A subagent the run says ended: the list then tells when, and how.
  const ended = Object.values(activeRun?.subagents ?? {})
    .filter((state) => isOver(state.status))
    .map((state) => state.id)
    .join(',')
  useEffect(() => {
    if (ended) void refreshSessions()
  }, [ended, refreshSessions])

  // The subagent shown beside the session, while that session is the one shown.
  const panelSession =
    panel && panel.parent === active ? sessions?.find((session) => session.id === panel.id) : undefined
  // Some sounds only play for a session that isn't being looked at, in any tab.
  const beside = panelSession?.id ?? null
  useEffect(() => (active === null ? undefined : announceSession(active)), [active])
  useEffect(() => (beside === null ? undefined : announceSession(beside)), [beside])
  // Its subagent deleted (elsewhere, or with a folder): the panel goes, with its history entry.
  const panelGone = !!panel && panel.id !== VOICE && panel.parent === active && !!sessions && panelSession === undefined
  useEffect(() => {
    if (panelGone) closePanel()
  }, [panelGone, closePanel])
  const subagentsInfo: SubagentsInfo | undefined =
    active === null || !sessions
      ? undefined
      : {
          sessions,
          live: activeRun?.subagents ?? NO_SUBAGENTS,
          running: activeRun?.running ?? activeSession?.running ?? false,
          // Only one the list has: a deleted one has nothing to show.
          onOpen: (id) => {
            if (sessions.some((session) => session.id === id)) openPanel(active, id)
          },
        }
  // A subagent opened as a session is read only: its parent's run gives it its work.
  const parentOfActive =
    activeSession?.parent_id != null ? sessions?.find((session) => session.id === activeSession.parent_id) : undefined

  const toggle = (folder: number) =>
    setCollapsed((current) => {
      const next = new Set(current)
      if (!next.delete(folder)) next.add(folder)
      writeCollapsed(next)
      return next
    })

  const createFolder = (name: string) =>
    api.createFolder(name, null).then(
      (folder) => setFolders((current) => sortFolders([...(current ?? []), folder])),
      fail,
    )

  const rename = (item: Item, name: string) => {
    if (item.kind === 'folder') {
      api.updateFolder(item.id, { name }).then(replaceFolder, fail)
    } else {
      api.updateSession(item.id, { title: name }).then(updateSession, fail)
    }
  }

  const move = (item: Item, folder: number | null) => {
    if (item.kind === 'folder') {
      api.updateFolder(item.id, { parent_id: folder }).then(replaceFolder, fail)
    } else {
      api.updateSession(item.id, { folder_id: folder }).then(updateSession, fail)
    }
    // Show where it went.
    if (folder !== null && collapsed.has(folder)) toggle(folder)
  }

  /** Saves a session, or makes it temporary again. */
  const save = (id: number, saved: boolean) =>
    api.updateSession(id, { saved }).then(updateSession, fail)

  const replaceFolder = (folder: Folder) =>
    setFolders((current) => sortFolders((current ?? []).map((f) => (f.id === folder.id ? folder : f))))

  const remove = (item: Item) => {
    if (item.kind === 'session') {
      setDeleting(sessions?.find((session) => session.id === item.id) ?? null)
      return
    }
    // Nothing is lost: what the folder held moves up to its parent, so reload both lists.
    api
      .deleteFolder(item.id)
      .then(() => Promise.all([api.folders(), api.sessions()]))
      .then(([folders, sessions]) => {
        setFolders(sortFolders(folders))
        setSessions(sessions)
      }, fail)
  }

  const confirmDelete = async () => {
    if (!deleting) return
    try {
      await api.deleteSession(deleting.id)
      setSessions((current) => (current ?? []).filter((session) => session.id !== deleting.id))
      if (active === deleting.id) select(null)
      setDeleting(null)
    } catch (err) {
      fail(err)
    }
  }

  return (
    // The tree sits in the margin left of the card, so the card keeps its full width and stays
    // centered when there's room.
    <div className={cx('chat-page', embed && 'chat-page--embed')}>
      {folders && sessions && !embed && (
        <SessionTree
          id={drawerId}
          className={cx(drawerOpen && 'chat-sidebar--open')}
          drawerOpen={drawerOpen}
          folders={folders}
          sessions={sessions}
          selected={active}
          busy={busy}
          waiting={waiting}
          collapsed={collapsed}
          onToggle={toggle}
          onSelect={(id) => closeDrawer(() => closePanel(() => select(id)))}
          onNewSession={() => closeDrawer(() => closePanel(() => select(null)))}
          onCreateFolder={createFolder}
          onRename={rename}
          onDelete={remove}
          onMove={move}
          onSave={(id, saved) => void save(id, saved)}
        />
      )}
      {drawerOpen && <div className="chat-drawer-backdrop" aria-hidden onClick={() => closeDrawer()} />}
      <div className={cx('chat-card', (panelSession || voiceOpen) && 'chat-card--panel')}>
        <div className="chat-column">
          {/* The session's title, when it's saved and whether it will go. On narrow frames always, as
              its title is the button that opens the sessions drawer. */}
          <header className={cx('chat-header', !activeSession && 'chat-header--new', embed && 'chat-header--embed')}>
            {!embed && (
            <button
              ref={drawerButton}
              type="button"
              className="chat-header-sessions"
              aria-label={`Sessions: ${activeSession?.title ?? (notFound ? 'Session not found' : 'New session')}`}
              aria-expanded={drawerOpen}
              aria-controls={drawerId}
              onClick={openDrawer}
            >
              <PanelLeft aria-hidden />
              <span className="chat-header-title">
                {activeSession?.title ?? (notFound ? 'Session not found' : 'New session')}
              </span>
              <ChevronDown aria-hidden />
            </button>
            )}
            {activeSession && <h2 className="chat-header-name">{activeSession.title}</h2>}
            <span className="chat-header-spacer" />
            {activeSession?.expires_at && (
              <span className="chat-header-expiry">{formatExpiry(activeSession.expires_at, now)}</span>
            )}
            {/* A subagent goes with its parent: it isn't saved on its own. */}
            {activeSession && activeSession.parent_id === null && (
              <IconButton
                className={cx('chat-header-save', activeSession.saved_at !== null && 'chat-header-save--saved')}
                variant="ghost"
                size="sm"
                label={activeSession.saved_at === null ? 'Save session' : 'Unsave session'}
                icon={activeSession.saved_at === null ? <Bookmark /> : <BookmarkCheck />}
                onClick={() => void save(activeSession.id, activeSession.saved_at === null)}
              />
            )}
            {embed && activeSession && (
              <a
                className="bx-button bx-button--ghost bx-button--sm chat-header-open"
                href={agentPageUrl(activeSession.id)}
                target="_top"
              >
                <ExternalLink aria-hidden />
                Open in agent
              </a>
            )}
          </header>
          {loadError ? (
            <Banner className="chat-load-error" title="Couldn't load the sessions">
              {loadError}
            </Banner>
          ) : providers === null && providersFailed ? (
            <Banner className="chat-load-error" title="Couldn't reach the model providers">
              Trying again…
            </Banner>
          ) : notFound ? (
            <EmptyState
              className="chat-empty"
              icon={<MessageSquareX />}
              title="Session not found"
              description={`Session ${selected} was deleted, or isn’t one of yours.`}
              action={embed ? undefined : <Button onClick={() => select(null)}>New session</Button>}
            />
          ) : embed && selected === null ? (
            <EmptyState
              className="chat-empty"
              icon={<MessageSquare />}
              title="No session"
              description="This page shows one session, and its address names none."
            />
          ) : folders === null || sessions === null || providers === null || missing ? (
            <div className="chat-loading">
              <span className="bx-spinner" aria-label="Loading" />
            </div>
          ) : providers.length === 0 || !choice ? (
            <EmptyState
              className="chat-empty"
              icon={<Plug />}
              title="No model provider"
              description="Install a provider package, such as Claude Code, and sign it in."
            />
          ) : (
            <Conversation
              key={active ?? 'new'}
              messages={messages}
              error={loadMessagesError}
              hasMore={hasMore}
              loadingOlder={loadingOlder}
              olderError={olderError}
              onLoadOlder={loadOlder}
              pending={pending && pending.session === active ? pending : null}
              reply={activeRun?.running ? activeRun.reply : null}
              replyKey={activeRun?.replyKey}
              runError={outdated ? null : (activeRun?.error ?? null)}
              running={activeRun?.running ?? false}
              compacting={!outdated && (activeRun?.compacting ?? false)}
              compactError={outdated ? null : (activeRun?.compactError ?? null)}
              approval={activeRun?.running ? activeRun.approval : null}
              liveResults={activeRun?.running ? activeRun.results : NO_RESULTS}
              current={activeRun?.running ? activeRun.current : null}
              onSend={submit}
              onStop={stop}
              queued={queued}
              onSendQueuedNow={sendQueuedNow}
              onRemoveQueued={removeQueued}
              draft={draftStore}
              // Embedded, it doesn't take the focus from the page around it, where the user may be
              // writing, nor scroll that page to itself.
              focusComposer={!embed || document.hasFocus()}
              voice={{
                open: voiceOpen,
                unavailable: canTalk ? null : NO_VOICE,
                onToggle: (text, files) => void toggleVoice(text, files),
              }}
              onAnswer={answer}
              reconnecting={!!activeRun?.reconnecting || unreachable}
              context={activeSession?.context ?? null}
              subagents={subagentsInfo}
              uis={uis}
              folds={folds}
              parent={parentOfActive && { title: parentOfActive.title, onOpen: () => select(parentOfActive.id) }}
              providers={providers}
              readOnly={activeSession?.parent_id != null}
              footer={
                <p className="chat-read-only">
                  A subagent’s session: its parent gives it its work.
                  {parentOfActive && (
                    <Button size="sm" variant="ghost" onClick={() => select(parentOfActive.id)}>
                      Open {parentOfActive.title}
                    </Button>
                  )}
                </p>
              }
              settings={
                <>
                  <ModelPicker providers={providers} choice={choice} onChoose={choose} />
                  {activeSession && isAutoModel(providers, choice) && (
                    <TierPicker phase={activeSession.phase} next={activeSession.next_phase} onChoose={chooseTier} />
                  )}
                  <Dropdown<Approvals>
                    label="Approvals"
                    value={approvals}
                    options={APPROVALS}
                    onChange={chooseApprovals}
                  />
                  <Dropdown<'on' | 'off'>
                    label="Work in branches"
                    description={BRANCHES_DESCRIPTION}
                    value={inBranches ? 'on' : 'off'}
                    options={ON_OFF}
                    onChange={(value) => chooseBranches(value === 'on')}
                  />
                </>
              }
            />
          )}
        </div>
        {panelSession && providers && providers.length > 0 && (
          <SubagentPanel
            session={panelSession}
            parent={activeSession}
            live={liveState(activeRun?.subagents ?? NO_SUBAGENTS, activeRun?.running ?? false, panelSession.id)}
            onClose={() => closePanel()}
            onOpenAsSession={() => closePanel(() => select(panelSession.id))}
            onFail={fail}
          />
        )}
        {voiceOpen && choice && providers && (
          <VoicePanel
            key={activeSession.id}
            session={activeSession.id}
            model={choice}
            providers={providers}
            onSent={(sent) => voiceSent(activeSession.id, sent)}
            onClose={() => closePanel()}
          />
        )}
      </div>

      <Modal
        open={deleting !== null}
        onClose={() => setDeleting(null)}
        icon={<Trash2 />}
        tone="rose"
        title="Delete this session?"
        description={deleting?.title}
        actions={
          <>
            <Button onClick={() => setDeleting(null)}>Cancel</Button>
            <Button variant="danger" onClick={() => void confirmDelete()}>
              Delete
            </Button>
          </>
        }
      />
    </div>
  )
}

const NO_SUBAGENTS: SubagentsInfo['live'] = {}
const NO_QUEUE: Queued[] = []

const APPROVALS = (['normal', 'relaxed'] as const).map((value) => ({
  value,
  label: APPROVALS_LABELS[value],
}))

const BRANCHES_DESCRIPTION =
  'Long side jobs run in a branch of this session, and only their result comes back. Finished work is folded to a note once you move on to something else. After a change, the next answer may take longer.'
const ON_OFF = [
  { value: 'off' as const, label: 'Off' },
  { value: 'on' as const, label: 'On' },
]

const isCompaction = (block: ContentBlock) => block.type === 'text' && block.compaction === true

/** A new session's title: the start of its first message. */
function titleFrom(text: string) {
  const line = text.split('\n', 1)[0].trim()
  return line.length > MAX_TITLE ? `${line.slice(0, MAX_TITLE - 1).trimEnd()}…` : line
}

const sortSessions = (sessions: Session[]) =>
  [...sessions].sort((a, b) => b.updated_at.localeCompare(a.updated_at) || b.id - a.id)

const sortFolders = (folders: Folder[]) =>
  [...folders].sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id)

function readSelected(): number | null {
  return parseId(location.hash.slice(1))
}

function parseId(text: string | null): number | null {
  const id = Number(text)
  return text && Number.isInteger(id) && id > 0 ? id : null
}

/** Whether this page is shown in a shell modal (`openModal`), e.g. a session the kanban opens,
 * rather than as the agent's own page: only the full page remembers and reopens the last session. */
const IN_MODAL = window.parent !== window && window.name.startsWith(MODAL_FRAME_NAME)

/** The session the page opens with: the URL's (a link, a notification), else on the full page the
 * one open last time in this browser, whose id then goes into the URL. `remembered` says it's the
 * latter, which may be gone since. */
function startSession(embed: boolean): { id: number | null; remembered: boolean } {
  const id = readSelected()
  if (id !== null || IN_MODAL || embed) return { id, remembered: false }
  const last = readLastSession()
  if (last === null) return { id: null, remembered: false }
  history.replaceState(null, '', `#${last}`)
  return { id: last, remembered: true }
}

/** The agent's full page in the shell for the session, from the embedded page's own URL
 * (`/pkg/<agent>/embed`). */
function agentPageUrl(id: number): string {
  const agent = /^\/pkg\/([^/]+)\//.exec(location.pathname)?.[1]
  return agent ? `/pages/${agent}/#${id}` : `./#${id}`
}

function readLastSession(): number | null {
  try {
    return parseId(localStorage.getItem(LAST_SESSION_KEY))
  } catch {
    return null
  }
}

function writeLastSession(id: number | null) {
  try {
    if (id === null) localStorage.removeItem(LAST_SESSION_KEY)
    else localStorage.setItem(LAST_SESSION_KEY, String(id))
  } catch {
    // Only remembered for this visit.
  }
}

function readCollapsed(): Set<number> {
  try {
    const stored = JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? '[]') as unknown
    return new Set(Array.isArray(stored) ? stored.filter((id) => typeof id === 'number') : [])
  } catch {
    return new Set()
  }
}

function writeCollapsed(collapsed: Set<number>) {
  try {
    localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...collapsed]))
  } catch {
    // Only remembered for this visit.
  }
}

/** Whether a request failed because the backend couldn't be reached: no answer, or the proxy or
 * tunnel in between failed. */
function cutOff(err: unknown): boolean {
  return err instanceof ConnectionLost || (err instanceof ApiError && err.status >= 502 && err.status <= 504)
}
