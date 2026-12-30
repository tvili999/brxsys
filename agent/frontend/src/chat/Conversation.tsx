import { Banner, Button, EmptyState, IconButton, cx } from '@brxsys/ui-kit'
import { ArrowDown, ChevronRight, Clock, Mic, Paperclip, Send, SlidersHorizontal, Sparkle, Square, Upload, X } from '@brxsys/ui-kit/icons'
import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type ReactNode,
} from 'react'
import {
  isToolResults,
  toolResults,
  type ContentBlock,
  type ContextSize,
  type FileBlock,
  type Message,
  type PackageUi,
  type Provider,
  type Queued,
  type ServedBy,
  type ToolResultBlock,
  type ToolUseBlock,
} from '../api'
import { useAttachments } from './attachments'
import { AttachmentChips, MessageFiles } from './FileChips'
import { FoldLine } from './FoldLine'
import { buildPieces, type Piece, type Source } from './chains'
import { matchCommands } from './commands'
import { foldedMessages, type FoldsInfo } from './folds'
import { ContextMeter } from './ContextMeter'
import { Markdown } from './Markdown'
import { APPROVALS_LABELS, servedByLabel } from './models'
import { SubagentCard, SubagentWait } from './Subagents'
import {
  START_TOOL,
  SubagentsContext,
  WAIT_TOOL,
  startTitles,
  waitIds,
  waitReports,
  type SubagentsInfo,
} from './subagentState'
import { callState } from './calls'
import { ToolCall } from './ToolCall'
import { ToolChain } from './ToolChain'
import { useTouchOnly } from './touch'
import { PackageUiFrame } from './PackageUiFrame'
import { UisContext, unlinkedUis, type UisInfo } from './uis'
import { messageKey } from './useSessionRun'

export type ConversationProps = {
  /** null while loading; empty for a new session. */
  messages: Message[] | null
  error: string | null
  /** The user's message (its text and files) until it's stored. */
  pending: { text: string; files: FileBlock[] } | null
  /** The reply as it comes, until it's stored; null when there's no run. */
  reply: ContentBlock[] | null
  /** What the reply's parts are keyed by (see `messageKey`). */
  replyKey?: string
  /** Why the last run failed. */
  runError: string | null
  /** Whether a reply is on the way: what's sent waits in the queue, and the composer offers Stop
   * while it's empty. */
  running: boolean
  /** Whether the run compacts the session rather than answering (or, with `runError`, did). */
  compacting: boolean
  /** Why the run's compaction by itself failed: it went on without it, and tries again. */
  compactError: string | null
  /** The tool call that waits for the user's approval. Sending a message declines it. */
  approval: Approval | null
  /** Results of the run's calls that finished, by call id, until they're stored. */
  liveResults: Record<string, ToolResultBlock>
  /** The call that runs now; calls of the run without a result and not running wait their turn. */
  current: string | null
  /** A message (with the files attached to it) or a command; false keeps it in the composer (e.g.
   * a command that can't run). */
  onSend: (text: string, files: FileBlock[]) => boolean
  onStop: () => void
  onAnswer: (call: string, approve: boolean) => void
  /** What the user sent while a run went on, waiting its turn: shown at the end, each of which
   * can be sent at once (stopping the run) or removed. */
  queued?: Queued[]
  onSendQueuedNow?: (item: number) => void
  onRemoveQueued?: (item: number) => void
  /** Where what the user writes is kept until it's sent, so it survives closing the page. */
  draft?: DraftStore
  /** Whether the composer takes the focus as the conversation opens. */
  focusComposer?: boolean
  /** The voice panel, which the composer's microphone opens and closes; none without it. */
  voice?: VoiceToggle
  /** The connection to the backend is down (or the run's stream broke off), and it's being made
   * again: a notice above the composer says so. */
  reconnecting?: boolean
  /** The session's settings (the model picker), in a bar above the composer that its settings
   * button opens. */
  settings?: ReactNode
  /** How full the session's context is, shown in the composer; null for a new session. */
  context: ContextSize | null
  /** No composer: the user only reads it (a subagent's), and answers its approvals. `footer`
   * shows in the composer's place. */
  readOnly?: boolean
  footer?: ReactNode
  /** The subagents its runs start, shown as cards; their calls show as tool calls without it. */
  subagents?: SubagentsInfo
  /** The packages' UIs its replies show; their links are just text without it. */
  uis?: UisInfo | null
  /** The session's folded parts, each under a line. */
  folds?: FoldsInfo | null
  /** For a subagent: the session that started it, which a side job's start links to. */
  parent?: ParentLink
  /** The providers there are, for the names of the models that answered. */
  providers?: Provider[]
  /** Scrolls to the call that waits for approval when one does (a subagent opened to answer it). */
  revealApproval?: boolean
  /** The session has older messages than the first one in `messages`: `onLoadOlder` loads them,
   * when the list is scrolled near its top. */
  hasMore?: boolean
  /** Older messages are on the way. */
  loadingOlder?: boolean
  /** Why loading older messages failed: the top of the list offers to try again. */
  olderError?: string | null
  /** Loads the older messages; `beforeAdding` is called right before they're shown. */
  onLoadOlder?: (beforeAdding: () => void) => void
}

/** A subagent's parent: its title, and how to open it. */
export type ParentLink = { title: string; onOpen: () => void }

export type Approval = { id: string; reason: string }

/** The composer's microphone: whether its panel is open, why it can't be (the browser has no speech
 * recognition), and what a click does, with what's in the composer. */
export type VoiceToggle = {
  open: boolean
  unavailable: string | null
  onToggle: (text: string, files: number) => void
}

/** Loads and saves what the user writes but hasn't sent. */
export type DraftStore = { load: () => Promise<string>; save: (text: string) => Promise<void> }

/** How long after the user's last keystroke what they write is saved, in ms. */
const DRAFT_SAVE_MS = 1000

const NO_QUEUE: Queued[] = []
const NO_PROVIDERS: Provider[] = []

/** How long after sending or removing a queued item the queue's buttons ignore clicks, in ms. */
const QUEUE_ACTION_GAP_MS = 500

/** How close to the end of the list counts as being at the end, in px: it then follows. */
const STICK_DISTANCE = 80

/** How long after the user's last input on the list a scroll still counts as theirs, in ms. */
const INPUT_WINDOW = 1000

/** How long after the list followed its end a scroll up without input is the browser settling
 * (WebKit scrolls the list when the composer takes the focus on load), in ms. Later, it's the
 * user's too: find in page, a screen reader, the scrollbar. */
const SETTLE_WINDOW = 500

/** How close to the top of the list older messages start loading, in px: a couple of screens, so
 * that they're there before a flick up reaches the top (putting the scroll back stops it in WebKit). */
const OLDER_DISTANCE = 1500

/** Keys that scroll the list when it (or something in it) has the focus. */
const SCROLL_KEYS = new Set(['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '])

/** Whether keys pressed in this element edit text rather than scroll the page. */
function editable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  return target.isContentEditable || target.matches('textarea, input, select')
}

/** Whether the list was scrolled up from where it was last, and not just pulled back to its end
 * because it got shorter or taller. */
function scrolledUp(element: HTMLElement, lastTop: number): boolean {
  const top = element.scrollTop
  return top < lastTop - 1 && element.scrollHeight - top - element.clientHeight > 1
}

/** Whether the list, scrolled up, was just pulled to its very end because it can scroll less
 * than before (it got taller, e.g. the keyboard closed): it's at the end then, so it follows
 * again. A late scroll event at the end while the list only grows (as during a reply) isn't
 * this, so it can't undo the user leaving the end. */
function clamped(element: HTMLElement, lastMax: number): boolean {
  const max = element.scrollHeight - element.clientHeight
  return max < lastMax - 1 && max - element.scrollTop <= 1
}

/** Whether something scrollable inside the list, from the element up to the list, takes a wheel
 * or key going up (a tool's output, a code block) rather than the list: it can still scroll up,
 * or it has just scrolled without its scroll event yet. Chromium scrolls before it sends the
 * wheel event, so the tick that brings a box to its top finds it there already; `seen` holds
 * where each box was at its last scroll event. */
function innerScrollsUp(from: Element | null, list: HTMLElement, seen?: WeakMap<Element, number>): boolean {
  for (let node = from; node && node !== list && list.contains(node); node = node.parentElement) {
    if (node.scrollHeight <= node.clientHeight) continue
    const was = seen?.get(node)
    if (node.scrollTop <= 0 && (was === undefined || Math.abs(was - node.scrollTop) < 1)) continue
    if (/auto|scroll/.test(getComputedStyle(node).overflowY)) return true
  }
  return false
}

export function Conversation({
  messages,
  error,
  pending,
  reply,
  replyKey = 'reply',
  runError,
  running,
  compacting,
  compactError,
  approval,
  liveResults,
  current,
  onSend,
  onStop,
  onAnswer,
  queued = NO_QUEUE,
  onSendQueuedNow,
  onRemoveQueued,
  draft,
  focusComposer = true,
  voice,
  reconnecting = false,
  settings,
  context,
  readOnly = false,
  footer,
  subagents,
  uis = null,
  folds = null,
  parent,
  providers = NO_PROVIDERS,
  revealApproval = false,
  hasMore = false,
  loadingOlder = false,
  olderError = null,
  onLoadOlder,
}: ConversationProps) {
  // A queued item leaves the list as soon as it's sent or removed, so the next one slides under the
  // pointer: a double click's second click (or a repeated key) mustn't act on that one too.
  const lastQueueAction = useRef(0)
  const queueAction = () => {
    const now = performance.now()
    if (now - lastQueueAction.current < QUEUE_ACTION_GAP_MS) return false
    lastQueueAction.current = now
    return true
  }

  const scroller = useRef<HTMLDivElement>(null)
  const content = useRef<HTMLDivElement>(null)
  const [settingsOpen, setSettingsOpen] = useState(readSettingsOpen)
  const toggleSettings = () => {
    setSettingsOpen(!settingsOpen)
    writeSettingsOpen(!settingsOpen)
  }

  /** Whether the list follows the conversation to its end; false once the user scrolled up to
   * read, until they're back at the end. */
  const stuck = useRef(true)
  /** Where the list was scrolled last, to tell the user scrolling up from the list growing. */
  const lastTop = useRef(0)
  /** How tall the list was then: when it changed since, so did the scroll, by the browser. */
  const lastHeight = useRef(0)
  /** How far the list could scroll then: when that shrank (the list got taller, e.g. the keyboard
   * closed), the browser pulls a list scrolled up a little back to its very end. */
  const lastMax = useRef(0)
  /** What in the list was last clicked or touched, if the list was: keys outside text fields
   * scroll it (or the scroller inside it that was clicked) then. */
  const pressed = useRef<Element | null>(null)
  /** When the user last wheeled, touched or clicked the list, or pressed a key that scrolls. */
  const lastInput = useRef(-Infinity)
  /** When the list last followed its end. */
  const lastFollow = useRef(-Infinity)
  /** A finger is on the list: following now would fight it. */
  const touching = useRef(false)
  /** A mouse button is down on the list, e.g. holding its scrollbar's thumb: a scroll is theirs. */
  const pressing = useRef(false)
  /** A fold in the list was opened or closed by the user: its growth isn't followed. */
  const toggled = useRef(false)
  /** ...and it was a chain's toggle: see the observer. */
  const toggledChain = useRef(false)
  /** Shows the button that jumps to the end. */
  const [behind, setBehind] = useState(false)

  /** Whether a scroll now is the user's. Right after following, only with their input: the
   * browser may scroll the list on its own then, and that mustn't stop it following. */
  const byUser = useCallback((element: HTMLElement) => {
    const now = performance.now()
    return (
      touching.current ||
      pressing.current ||
      now - lastInput.current < INPUT_WINDOW ||
      // Without input, a scroll as the list gets shorter or taller is the browser's (WebKit
      // scrolls it up when the composer grows a line), not the user's.
      (now - lastFollow.current > SETTLE_WINDOW && element.clientHeight === lastHeight.current)
    )
  }, [])

  /** The user left the end to read: stop following, and offer the way back. */
  const leave = useCallback(() => {
    const element = scroller.current
    if (!element || element.scrollHeight - element.clientHeight <= 1) return
    stuck.current = false
    setBehind(true)
  }, [])

  const follow = useCallback(() => {
    const element = scroller.current
    // A fold the user opened or closed just now: the observer sees what it did to the size, and
    // keeps them where they are. Following before it does (the reply grew in the same frame)
    // would snap to the end.
    if (!element || touching.current || toggled.current) return
    // The user scrolled up just now, and the scroll event isn't here yet (WebKit sends it late):
    // the list may have grown in between, so this is the last moment to leave them there.
    if (byUser(element) && scrolledUp(element, lastTop.current)) leave()
    if (!stuck.current && clamped(element, lastMax.current)) {
      stuck.current = true
      setBehind(false)
    }
    lastMax.current = element.scrollHeight - element.clientHeight
    if (!stuck.current) return
    element.scrollTop = element.scrollHeight
    lastTop.current = element.scrollTop
    lastHeight.current = element.clientHeight
    lastMax.current = element.scrollHeight - element.clientHeight
    lastFollow.current = performance.now()
  }, [byUser, leave])

  const jump = useCallback(() => {
    // Whatever the finger was on, it's off the list now.
    touching.current = false
    stuck.current = true
    setBehind(false)
    lastInput.current = -Infinity
    follow()
  }, [follow])

  const onScroll = () => {
    const element = scroller.current
    if (!element) return
    const user = byUser(element)
    const distance = element.scrollHeight - element.scrollTop - element.clientHeight
    if (user && scrolledUp(element, lastTop.current)) stuck.current = false
    // Back near the end: follow again, once the list moved down to it, was pulled to its very end
    // by getting taller, or can't scroll at all. A late scroll event from an earlier follow, near
    // the end, mustn't undo the user leaving it.
    else if (
      distance <= STICK_DISTANCE &&
      (stuck.current ||
        element.scrollTop > lastTop.current + 1 ||
        clamped(element, lastMax.current) ||
        element.scrollHeight - element.clientHeight <= 1)
    )
      stuck.current = true
    lastTop.current = element.scrollTop
    lastHeight.current = element.clientHeight
    lastMax.current = element.scrollHeight - element.clientHeight
    setBehind(!stuck.current)
    // Scrolled away from the end by the browser rather than the user: back to it.
    if (stuck.current && !user && distance > 1) follow()
  }

  // What the user does on the list. An upward wheel or a finger leaves the end at once, before the
  // next chunk of a reply follows it: setting scrollTop then cancels WebKit's wheel scrolling.
  useEffect(() => {
    const element = scroller.current
    if (!element) return
    const input = () => (lastInput.current = performance.now())
    // Where each scroller inside the list was at its last scroll event (see innerScrollsUp).
    const seen = new WeakMap<Element, number>()
    const onInnerScroll = (event: Event) => {
      const target = event.target
      if (target instanceof Element && target !== element) seen.set(target, target.scrollTop)
    }
    const onWheel = (event: WheelEvent) => {
      // A pinch on a trackpad (ctrl+wheel) zooms; it doesn't scroll.
      if (event.ctrlKey) return
      input()
      // Only a mostly upward wheel that the list itself takes leaves the end at once. A sideways
      // swipe (Shift+wheel scrolls sideways too), or one an inner scroller takes, may not move the
      // list: if it does, onScroll sees it.
      if (
        event.deltaY < 0 &&
        !event.shiftKey &&
        Math.abs(event.deltaY) > Math.abs(event.deltaX) &&
        element.scrollTop > 0 &&
        !innerScrollsUp(event.target instanceof Element ? event.target : null, element, seen)
      )
        leave()
    }
    // A touch's end goes to the node it started on, even once React has removed that node (the
    // writing reply is swapped for the stored message when the run ends); it then never reaches
    // the list. So listen for it on that node itself. Each finger on the list is tracked by its
    // identifier with the node it started on: two fingers may share a node (a pinch), and a
    // finger elsewhere (on the composer) may still be down when the last one on the list lifts.
    const fingers = new Map<number, EventTarget>()
    // The touches an event started or ended. An event without them (a script's plain Event) is
    // one finger on its target.
    const changed = (event: TouchEvent) =>
      event.changedTouches
        ? Array.from(event.changedTouches, (touch) => ({ id: touch.identifier, target: touch.target }))
        : event.target
          ? [{ id: -1, target: event.target }]
          : []
    const listened = new Set<EventTarget>()
    /** Forgets the fingers that are no longer down, and stops listening on their nodes. */
    const release = (event: TouchEvent) => {
      const down = new Set(Array.from(event.touches ?? [], (touch) => touch.identifier))
      const had = fingers.size > 0
      for (const id of fingers.keys()) if (!down.has(id)) fingers.delete(id)
      const still = new Set(fingers.values())
      for (const target of listened) {
        if (still.has(target)) continue
        target.removeEventListener('touchend', onTouchEnd as EventListener)
        target.removeEventListener('touchcancel', onTouchEnd as EventListener)
        listened.delete(target)
      }
      return had && fingers.size === 0
    }
    function onTouchEnd(event: TouchEvent) {
      // Only a finger from the list is input: a tap on the composer mustn't make the browser's
      // scroll when the keyboard opens count as the user's.
      if (changed(event).some((touch) => fingers.has(touch.id))) input()
      if (!release(event)) return
      touching.current = false
      // Catch up with what came while the finger was down, unless it scrolled up.
      follow()
    }
    const onTouchStart = (event: TouchEvent) => {
      input()
      // A finger whose end was never seen is gone if it isn't among the touches now.
      release(event)
      touching.current = true
      for (const { id, target } of changed(event)) {
        fingers.set(id, target)
        if (listened.has(target)) continue
        listened.add(target)
        target.addEventListener('touchend', onTouchEnd as EventListener)
        target.addEventListener('touchcancel', onTouchEnd as EventListener)
      }
    }
    // Keys typed into the composer (Space, arrows) don't scroll the list: when the composer grows
    // a line, WebKit scrolls the list up, and that mustn't count as the user's.
    const onKey = (event: KeyboardEvent) => {
      if (!SCROLL_KEYS.has(event.key) || editable(event.target)) return
      input()
      // A key that scrolls the list up leaves the end at once, like the wheel: WebKit's smooth
      // scroll would be cancelled by the next chunk's follow.
      const up = ['ArrowUp', 'PageUp', 'Home'].includes(event.key) || (event.key === ' ' && event.shiftKey)
      // With the focus on the page itself, keys scroll what was clicked last, so the list only if
      // it was; otherwise they may scroll nothing, and a scroll they do cause still leaves in
      // onScroll. A scroller inside the list that can still go up takes the key itself.
      const target = event.target
      const from =
        target === document.body ? pressed.current : target instanceof Element && element.contains(target) ? target : null
      if (up && from && element.scrollTop > 0 && !innerScrollsUp(from, element)) leave()
    }
    const onPress = (event: Event) => {
      const target = event.target
      pressed.current = target instanceof Element && element.contains(target) ? target : null
    }
    // A button held down (the scrollbar's thumb, maybe for a while before dragging) is input until
    // it's let go. Some browsers send no pointerup after a scrollbar drag: a move with no button
    // down ends it too.
    const onPointerDown = (event: PointerEvent) => {
      input()
      if (event.pointerType === 'mouse') pressing.current = true
    }
    const onPointerUp = () => {
      if (!pressing.current) return
      pressing.current = false
      input()
    }
    const onPointerMove = (event: PointerEvent) => {
      if (pressing.current && event.buttons === 0) onPointerUp()
    }
    element.addEventListener('scroll', onInnerScroll, { capture: true, passive: true })
    element.addEventListener('wheel', onWheel, { passive: true })
    element.addEventListener('touchstart', onTouchStart, { passive: true })
    element.addEventListener('touchmove', input, { passive: true })
    // Ends of fingers that are still attached, or of fingers elsewhere, also tell which are down.
    window.addEventListener('touchend', onTouchEnd, true)
    window.addEventListener('touchcancel', onTouchEnd, true)
    // The scrollbar or the list pressed with the mouse; keys scroll the list from anywhere in the
    // page but a text field.
    element.addEventListener('pointerdown', onPointerDown)
    window.addEventListener('pointerup', onPointerUp, true)
    window.addEventListener('pointercancel', onPointerUp, true)
    window.addEventListener('pointermove', onPointerMove, true)
    window.addEventListener('blur', onPointerUp)
    window.addEventListener('keydown', onKey, true)
    window.addEventListener('pointerdown', onPress, true)
    return () => {
      element.removeEventListener('scroll', onInnerScroll, { capture: true })
      element.removeEventListener('wheel', onWheel)
      element.removeEventListener('touchstart', onTouchStart)
      element.removeEventListener('touchmove', input)
      window.removeEventListener('touchend', onTouchEnd, true)
      window.removeEventListener('touchcancel', onTouchEnd, true)
      for (const target of listened) {
        target.removeEventListener('touchend', onTouchEnd as EventListener)
        target.removeEventListener('touchcancel', onTouchEnd as EventListener)
      }
      element.removeEventListener('pointerdown', onPointerDown)
      window.removeEventListener('pointerup', onPointerUp, true)
      window.removeEventListener('pointercancel', onPointerUp, true)
      window.removeEventListener('pointermove', onPointerMove, true)
      window.removeEventListener('blur', onPointerUp)
      window.removeEventListener('keydown', onKey, true)
      window.removeEventListener('pointerdown', onPress, true)
    }
  }, [follow, leave])

  // Older messages added above keep what's in view where it is (WebKit has no scroll anchoring, and
  // Chromium's may pick another anchor). The list's position and height are noted right before
  // they're shown (`noteBeforeOlder`), and the scroll is put back before anything else sees it.
  const firstId = messages?.[0]?.id
  /** The first message in the list as last shown. */
  const shownFirst = useRef(firstId)
  /** Where the list was scrolled and how tall it was before older messages came, and which
   * message was first then. */
  const beforeOlder = useRef<{ top: number; height: number; first: number | undefined } | null>(null)
  const noteBeforeOlder = useCallback(() => {
    const element = scroller.current
    if (element)
      beforeOlder.current = { top: element.scrollTop, height: element.scrollHeight, first: shownFirst.current }
  }, [])
  useLayoutEffect(() => {
    const element = scroller.current
    const was = beforeOlder.current
    const first = shownFirst.current
    shownFirst.current = firstId
    beforeOlder.current = null
    // Only for the messages it was noted for (none came meanwhile, e.g. the session loaded again).
    if (!element || !was || was.first !== first || firstId === undefined || first === undefined || firstId >= first)
      return
    element.scrollTop = was.top + (element.scrollHeight - was.height)
    // Neither the user's scroll nor the browser's: following, leaving the end and "Jump to latest"
    // stay as they were, and what tells those apart starts from here.
    lastTop.current = element.scrollTop
    lastHeight.current = element.clientHeight
    lastMax.current = element.scrollHeight - element.clientHeight
  }, [firstId])

  // Follow the conversation to its end as it grows: new messages and the reply as it comes.
  useLayoutEffect(follow, [
    follow,
    messages,
    pending,
    reply,
    runError,
    approval,
    liveResults,
    compacting,
    compactError,
    queued,
  ])

  // ...and whatever grows or shrinks it after rendering: images, fonts, the on-screen keyboard
  // shrinking the list, a resized window.
  useEffect(() => {
    const element = scroller.current
    const inner = content.current
    if (!element || !inner || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(() => {
      if (toggled.current) {
        // The user opened a fold: stay where they are, and offer the way back if it pushed the
        // end away. A chain's toggle by any amount: near the end still following, its next call
        // would snap to the end after all.
        const limit = toggledChain.current ? 1 : STICK_DISTANCE
        toggled.current = false
        toggledChain.current = false
        const distance = element.scrollHeight - element.scrollTop - element.clientHeight
        if (distance > limit) {
          stuck.current = false
          setBehind(true)
        } else if (distance <= 1 && !stuck.current) {
          // It left them at the very end (a fold closed again after a peek): follow again. The
          // scroll didn't move, so no scroll event comes to see that.
          stuck.current = true
          setBehind(false)
        }
        lastTop.current = element.scrollTop
        lastMax.current = element.scrollHeight - element.clientHeight
        return
      }
      follow()
    })
    observer.observe(element)
    observer.observe(inner)
    const viewport = window.visualViewport
    viewport?.addEventListener('resize', follow)
    return () => {
      observer.disconnect()
      viewport?.removeEventListener('resize', follow)
    }
  }, [follow])

  // Older messages load when the top of the list comes near the view, also when what's loaded
  // doesn't fill it, until there are none; not while a page is on the way, nor after one failed
  // (the row at the top offers to try again). Asked on each scroll too: an intersection observer
  // only tells changes it saw, and WebKit may miss the row leaving and coming back between two.
  const older = useRef<HTMLDivElement>(null)
  const olderState = useRef({ hasMore, loadingOlder, olderError, onLoadOlder })
  useLayoutEffect(() => {
    olderState.current = { hasMore, loadingOlder, olderError, onLoadOlder }
  })
  const loadOlder = useCallback(() => olderState.current.onLoadOlder?.(noteBeforeOlder), [noteBeforeOlder])
  const loadOlderIfNear = useCallback(() => {
    const element = scroller.current
    const row = older.current
    const { hasMore, loadingOlder, olderError } = olderState.current
    // Not shown (no height): nothing to fill.
    if (!element || !row || !hasMore || loadingOlder || olderError || element.clientHeight === 0) return
    if (row.getBoundingClientRect().bottom > element.getBoundingClientRect().top - OLDER_DISTANCE) loadOlder()
  }, [loadOlder])
  useEffect(loadOlderIfNear, [loadOlderIfNear, messages, hasMore, loadingOlder, olderError])
  const olderRow = messages !== null && hasMore
  useEffect(() => {
    const element = scroller.current
    const row = older.current
    if (!olderRow || !element || !row || typeof IntersectionObserver === 'undefined') return
    const observer = new IntersectionObserver(loadOlderIfNear, {
      root: element,
      rootMargin: `${OLDER_DISTANCE}px 0px 0px 0px`,
    })
    observer.observe(row)
    return () => observer.disconnect()
  }, [olderRow, loadOlderIfNear])

  // Files dropped anywhere on the conversation go to the composer.
  const attachments = useAttachments()
  const [dropping, setDropping] = useState(false)
  const carriesFiles = (event: DragEvent) => !readOnly && event.dataTransfer.types.includes('Files')
  // Files dropped anywhere else on the page are refused, rather than opened in the page's place.
  useEffect(() => {
    const refuse = (event: globalThis.DragEvent) => {
      if (event.defaultPrevented || !event.dataTransfer?.types.includes('Files')) return
      event.preventDefault()
      event.dataTransfer.dropEffect = 'none'
    }
    window.addEventListener('dragover', refuse)
    window.addEventListener('drop', refuse)
    return () => {
      window.removeEventListener('dragover', refuse)
      window.removeEventListener('drop', refuse)
    }
  }, [])

  const send = (text: string, files: FileBlock[]) => {
    if (!onSend(text, files)) return false
    // What's sent shows at the end, wherever the user was reading.
    jump()
    return true
  }

  const empty = messages?.length === 0 && pending === null && reply === null && queued.length === 0
  const results = useMemo(() => {
    const results = toolResults(messages ?? [])
    for (const [id, result] of Object.entries(liveResults)) results.set(id, result)
    return results
  }, [messages, liveResults])
  // What the wait calls loaded told of each subagent, for their cards: only what its session doesn't
  // tell yet (see useSubagent).
  const subagentsContext = useMemo(() => {
    if (!subagents) return null
    const said = reply ? [...(messages ?? []), { content: reply }] : (messages ?? [])
    return { ...subagents, reports: waitReports(said, results), titles: startTitles(said, results) }
  }, [subagents, messages, reply, results])

  // A call that comes to wait for approval while the user reads elsewhere in the list is scrolled
  // to, when that's what the conversation was opened for.
  const approvalId = approval?.id
  useEffect(() => {
    const element = scroller.current
    if (!revealApproval || !approvalId || !element) return
    const waiting = element.querySelector('.chat-tool--waiting')
    if (!waiting) return
    const box = waiting.getBoundingClientRect()
    const view = element.getBoundingClientRect()
    if (box.top >= view.top && box.bottom <= view.bottom) return
    waiting.scrollIntoView({ block: 'center' })
  }, [revealApproval, approvalId, messages])

  // Calls of the run that haven't given a result yet: they're running.
  const waiting = running && (messages ?? []).some((message) =>
    message.content.some((block) => block.type === 'tool_use' && !results.has(block.id)),
  )

  // The messages and the reply, with tool calls in a row grouped into chains across them.
  const showReply = reply !== null && !compacting && (reply.length > 0 || !waiting)
  const unlinked = useMemo(
    () => unlinkedUis(messages ?? [], uis?.uis ?? null, running),
    [messages, uis, running],
  )
  const pieces = useMemo(() => {
    const folded = foldedMessages(messages ?? [], folds?.folds ?? [])
    const sources: Source[] = (messages ?? [])
      .filter((message) => !isToolResults(message))
      .map((message) => ({
        key: messageKey(message.id),
        role: message.role,
        blocks: message.content,
        running,
        folded: folded.get(message.id),
        servedBy: message.served_by,
        uis: unlinked.get(message.id),
      }))
    if (showReply && reply) sources.push({ key: replyKey, role: 'assistant', blocks: reply, running: true, writing: true })
    const card = (block: ToolUseBlock, running: boolean) =>
      subagentsContext !== null && cardKind(block, callState(block, results, running, current, approval), results) !== null
    return buildPieces(sources, card, pending !== null || (running && compacting))
  }, [messages, folds, unlinked, reply, replyKey, showReply, running, compacting, pending, results, current, approval, subagentsContext])
  /** The folds that are open, by number. */
  const [openFolds, setOpenFolds] = useState<ReadonlySet<number>>(new Set())
  const toggleFold = (number: number) => {
    const next = new Set(openFolds)
    if (!next.delete(number)) next.add(number)
    setOpenFolds(next)
  }
  /** The stored pieces, with the work of a closed fold left out. Its line is where the work starts. */
  const renderStored = () => {
    const lines = new Set<number>()
    return pieces.flatMap((piece) => {
      const fold = piece.fold
      if (piece.reply) return []
      if (!fold || !folds) return [renderPiece(piece)]
      const open = openFolds.has(fold.number)
      const first = !lines.has(fold.number)
      lines.add(fold.number)
      return [
        first && (
          <FoldLine
            key={`fold:${fold.number}`}
            fold={fold}
            open={open}
            running={running}
            onToggle={() => toggleFold(fold.number)}
            onUnfold={() => folds.onUnfold(fold.number)}
          />
        ),
        open && renderPiece(piece),
      ]
    })
  }
  const renderPiece = (piece: Piece) =>
    piece.kind === 'chain' ? (
      <ToolChain
        key={piece.key}
        entries={piece.entries}
        live={piece.live}
        results={results}
        current={current}
        approval={approval}
        onAnswer={onAnswer}
      />
    ) : piece.kind === 'writing' ? (
      <Bubble key={piece.key} role={piece.role} text="" writing />
    ) : piece.kind === 'files' ? (
      <MessageFiles key={piece.key} files={piece.files} />
    ) : piece.kind === 'uis' ? (
      <UnlinkedUis key={piece.key} uis={piece.uis} />
    ) : (
      <BlockView
        key={piece.key}
        piece={piece}
        results={results}
        current={current}
        approval={approval}
        onAnswer={onAnswer}
        providers={providers}
        parent={parent}
      />
    )

  return (
    <SubagentsContext.Provider value={subagentsContext}>
    <UisContext.Provider value={uis}>
    <section
      className={cx('chat-main', readOnly && 'chat-main--read-only')}
      onDragEnter={(event) => {
        if (!carriesFiles(event)) return
        event.preventDefault()
        setDropping(true)
      }}
      onDragOver={(event) => {
        if (!carriesFiles(event)) return
        event.preventDefault()
        event.dataTransfer.dropEffect = 'copy'
        setDropping(true)
      }}
      onDragLeave={(event) => {
        // Only leaving the conversation, not moving between what's in it.
        if (event.relatedTarget instanceof Node && event.currentTarget.contains(event.relatedTarget)) return
        setDropping(false)
      }}
      onDrop={(event) => {
        setDropping(false)
        if (!carriesFiles(event)) return
        event.preventDefault()
        attachments.add(event.dataTransfer.files)
      }}
    >
      {dropping && (
        <div className="chat-drop" aria-hidden>
          <Upload />
          Drop files to attach them
        </div>
      )}
      <div
        className="chat-messages"
        ref={scroller}
        onScroll={() => {
          onScroll()
          loadOlderIfNear()
        }}
        // A fold opened or closed by the user: its growth isn't followed (see the observer).
        onClickCapture={(event) => {
          if (!(event.target instanceof Element) || !event.target.closest('summary, .chat-chain-toggle, .chat-fold-toggle')) return
          toggled.current = true
          toggledChain.current = !!event.target.closest('.chat-chain-toggle')
          // In case it didn't change the size after all.
          requestAnimationFrame(() =>
            requestAnimationFrame(() => {
              toggled.current = false
              toggledChain.current = false
            }),
          )
        }}
      >
        <div className="chat-messages-content" ref={content}>
          {error && <Banner title="Couldn't load the messages">{error}</Banner>}
          {messages === null && !error && (
            <div className="chat-loading">
              <span className="bx-spinner" aria-label="Loading" />
            </div>
          )}
          {empty && <EmptyState className="chat-empty" icon={<Sparkle />} title="New session" />}
          {olderRow && (
            <div ref={older} className="chat-older">
              {olderError ? (
                <>
                  <span className="chat-older-error" title={olderError}>
                    Couldn’t load older messages: {olderError}
                  </span>
                  <Button size="sm" variant="ghost" onClick={loadOlder}>
                    Retry
                  </Button>
                </>
              ) : (
                <span className="chat-older-loading" role={loadingOlder ? 'status' : undefined}>
                  <span className="bx-spinner" aria-hidden />
                  Loading older messages…
                </span>
              )}
            </div>
          )}
          {/* One list, so that a chain (or a call) keeps its component when the reply that has it
              is stored, and with it its state: open or closed, what slides. */}
          {[
            ...renderStored(),
            pending !== null && <Bubble key="pending" role="user" text={pending.text} pending />,
            pending !== null && <MessageFiles key="pending-files" files={pending.files} pending />,
            running && compacting && (
              <p key="compacting" className="chat-note chat-compacting" role="status">
                <span className="bx-spinner" aria-hidden />
                Compacting the conversation…
              </p>
            ),
            compactError && !compacting && (
              <Banner key="compact-error" className="chat-run-error" title="Couldn't compact the conversation automatically">
                {compactError}. It went on without it, and tries again before the next request.
              </Banner>
            ),
            ...pieces.filter((piece) => piece.reply).map(renderPiece),
          ]}
          {queued.map((item) => (
            <QueuedBubble
              key={`q${item.id}`}
              item={item}
              onSendNow={() => queueAction() && onSendQueuedNow?.(item.id)}
              onRemove={() => queueAction() && onRemoveQueued?.(item.id)}
            />
          ))}
          {runError && (
            <Banner
              className="chat-run-error"
              title={compacting ? "Couldn't compact the conversation" : 'The reply failed'}
            >
              {runError}
            </Banner>
          )}
        </div>
      </div>
      <div className="chat-input">
        {/* The settings bar and the way back to the end float over the end of the conversation,
            so showing them moves nothing. */}
        <div className="chat-above">
          {reconnecting && (
            <p className="chat-reconnecting" role="status">
              <span className="bx-spinner" aria-hidden />
              Reconnecting…
            </p>
          )}
          {behind && (
            <button
              type="button"
              className="chat-jump"
              // Tapped without taking the focus from the text, so a phone's keyboard stays open.
              onPointerDown={(event) => event.preventDefault()}
              onClick={jump}
            >
              <ArrowDown aria-hidden />
              Jump to latest
            </button>
          )}
          {settings && settingsOpen && <div className="chat-settings">{settings}</div>}
        </div>
        {readOnly ? (
          footer
        ) : (
          <Composer
            attachments={attachments}
            busy={pending !== null}
            running={running}
            answering={approval !== null}
            onSend={send}
            onStop={onStop}
            draft={draft}
            autoFocus={focusComposer}
            voice={voice}
            settingsOpen={settings ? settingsOpen : undefined}
            onToggleSettings={toggleSettings}
            context={context}
          />
        )}
      </div>
    </section>
    </UisContext.Provider>
    </SubagentsContext.Provider>
  )
}

/** Which card a call shows as among the subagents' (a start, or a wait for them), if it does:
 * unless it needs an answer, failed, or won't run; those show as the calls they are. */
function cardKind(
  block: ToolUseBlock,
  state: ReturnType<typeof callState>,
  results: Map<string, ToolResultBlock>,
): 'start' | 'wait' | null {
  const plain = state === 'waiting' || state === 'not-run' || !!results.get(block.id)?.is_error
  if (plain) return null
  if (block.name === START_TOOL) return 'start'
  if (block.name === WAIT_TOOL && waitIds(block.input)) return 'wait'
  return null
}

/** A block of a message (or of the reply) outside a chain: reasoning folded away, text as a
 * bubble, a tool call as a row, or a subagent's card. */
function BlockView({
  piece,
  results,
  current,
  approval,
  onAnswer,
  providers,
  parent,
}: {
  piece: Extract<Piece, { kind: 'block' }>
  results: Map<string, ToolResultBlock>
  current: string | null
  approval: Approval | null
  onAnswer: (call: string, approve: boolean) => void
  providers: Provider[]
  parent: ParentLink | undefined
}) {
  const subagents = useContext(SubagentsContext)
  const { role, block } = piece
  if (block.type === 'text' && block.compaction) {
    return <Compaction text={block.text} auto={block.auto} kept={piece.kept} />
  }
  if (block.type === 'text' && block.watchdog !== undefined) {
    return <Watchdog from={block.watchdog} text={block.text} />
  }
  if (block.type === 'text' && block.note !== undefined) {
    return <PackageNote from={block.note} text={block.text} />
  }
  if (block.type === 'text' && block.side_job) {
    return (
      <p className="chat-side-job">
        Knows the conversation up to here
        {parent && (
          <>
            {': '}
            <button type="button" onClick={parent.onOpen}>
              {parent.title}
            </button>
          </>
        )}
      </p>
    )
  }
  if (block.type === 'text' && block.approvals) {
    return (
      <p className="chat-note">
        {/* A level that's gone shows by its name. */}
        Approvals: {APPROVALS_LABELS[block.approvals] ?? block.approvals}
      </p>
    )
  }
  if (block.type === 'text' && block.ui_answer) {
    return <p className="chat-note">You answered {block.ui_answer.ui}</p>
  }
  if (block.type === 'text') {
    // The same with and without what answered it, which comes once it's stored: nothing in the
    // bubble starts over then.
    return (
      <>
        <Bubble role={role} text={block.text} writing={piece.writing} />
        <ServedByLabel served={piece.servedBy} providers={providers} />
      </>
    )
  }
  if (block.type === 'thinking') return <Bubble role={role} text="" thinking={block.thinking} />
  if (block.type !== 'tool_use') return null
  const result = results.get(block.id) ?? null
  const state = callState(block, results, piece.running, current, approval)
  const card = subagents ? cardKind(block, state, results) : null
  if (card === 'start') return <SubagentCard call={block.id} input={block.input} result={result} />
  if (card === 'wait') return <SubagentWait ids={waitIds(block.input)!} state={state} />
  return (
    <ToolCall
      name={block.name}
      input={block.input}
      result={result}
      state={state}
      approval={approval?.id === block.id ? approval.reason : ''}
      onAnswer={(approve) => onAnswer(block.id, approve)}
    />
  )
}

/** What answered a reply, under its text, when it went through a route (or an auto model's tier):
 * what the session's model doesn't say. */
function ServedByLabel({ served, providers }: { served: ServedBy | undefined; providers: Provider[] }) {
  if (!served?.route) return null
  return (
    <p className="chat-served-by" title={`Route: ${served.route}`}>
      {servedByLabel(served, providers)}
    </p>
  )
}

/** UIs the agent made and never linked in its reply, below it: as blocks, where they can be. */
function UnlinkedUis({ uis }: { uis: PackageUi[] }) {
  return (
    <div className="chat-bubble chat-bubble--assistant chat-unlinked-uis">
      {uis.map((ui) => (
        <PackageUiFrame
          key={ui.id}
          ui={ui}
          display={ui.display.includes('block') ? 'block' : 'inline'}
          label={`${ui.package}/${ui.name}`}
        />
      ))}
    </div>
  )
}

/** Where the session was compacted: the model sees the conversation from here on, starting with
 * the summary, which unfolds. One the run wrote by itself says so, how full the context was, and
 * whether it kept the messages it was answering. */
function Compaction({ text, auto, kept }: { text: string; auto?: number; kept: number }) {
  // The bracketed line before the summary tells the model what it is; the divider says it here.
  const summary = text.replace(/^\[[^\]]*\]\s*/, '')
  return (
    <div className="chat-compaction">
      <p className="chat-compaction-rule">
        {/* Past 100% when the window was a guess, or a run went past it before it could compact. */}
        {auto === undefined
          ? 'Conversation compacted'
          : `Compacted automatically (context ${Math.min(auto, 100)}% full)`}
      </p>
      {kept > 0 && (
        <p className="chat-compaction-kept">
          {kept === 1
            ? 'The message it was answering was kept word for word.'
            : `The ${kept} messages it was answering were kept word for word.`}
        </p>
      )}
      <details className="chat-thinking chat-compaction-summary">
        <summary>Summary</summary>
        <div className="chat-compaction-text">
          <Markdown text={summary} />
        </div>
      </details>
    </div>
  )
}

/** A message a package sent in the user's name, such as the kanban's watchdog nudging a step: on
 * the user's side, but labelled and set apart from what they wrote. */
function Watchdog({ from, text }: { from: string; text: string }) {
  return (
    <div className="chat-watchdog">
      <p className="chat-watchdog-label">{from ? `Watchdog · ${from}` : 'Watchdog'}</p>
      <div className="chat-bubble chat-bubble--watchdog">{text}</div>
    </div>
  )
}

/** A note a package added for the user without asking for a reply, such as a script's reminder: in
 * the middle, as neither side said it, and labelled with where it came from. */
function PackageNote({ from, text }: { from: string; text: string }) {
  return (
    <div className="chat-package-note">
      <p className="chat-package-note-label">{from ? `Note · ${from}` : 'Note'}</p>
      <div className="chat-bubble chat-bubble--note">{text}</div>
    </div>
  )
}

function Bubble({
  role,
  text,
  thinking = '',
  pending = false,
  writing = false,
}: {
  role: Message['role']
  text: string
  /** Reasoning the provider showed, folded away above the text. */
  thinking?: string
  /** Not stored yet. */
  pending?: boolean
  /** Still coming: ends in a caret, or shows dots before the first word. */
  writing?: boolean
}) {
  return (
    <>
      {thinking && (
        <details className="chat-thinking">
          <summary>Thinking</summary>
          <p>{thinking}</p>
        </details>
      )}
      {(text || writing) && (
        <div
          className={cx(
            'chat-bubble',
            `chat-bubble--${role}`,
            pending && 'chat-bubble--pending',
            writing && 'chat-bubble--writing',
          )}
        >
          {!text ? (
            <span className="chat-dots" aria-label="Writing" />
          ) : role === 'assistant' ? (
            <Markdown text={text} writing={writing} uis />
          ) : (
            text
          )}
        </div>
      )}
    </>
  )
}

/** A message waiting in the session's queue for the run to end. */
function QueuedBubble({ item, onSendNow, onRemove }: { item: Queued; onSendNow: () => void; onRemove: () => void }) {
  const answer = item.ui_id !== null
  const text = answer
    ? 'Your answer'
    : item.kind === 'compact'
      ? `/compact${item.text ? ` ${item.text}` : ''}`
      : item.text
  return (
    <div className="chat-queued">
      {text && <div className="chat-bubble chat-bubble--user chat-bubble--pending chat-bubble--queued">{text}</div>}
      <MessageFiles files={item.files ?? []} pending />
      <div className="chat-queued-bar">
        <span className="chat-queued-label">
          <Clock aria-hidden />
          Queued
        </span>
        <Button size="sm" variant="ghost" icon={<Send />} onClick={onSendNow}>
          Send it now
        </Button>
        {!answer && (
          <IconButton size="sm" variant="ghost" label="Remove from the queue" icon={<X />} onClick={onRemove} />
        )}
      </div>
    </div>
  )
}

/** Enter sends, Shift+Enter starts a new line; the box grows with the text. Typing `/` opens the
 * commands that fit: arrows pick one, Tab or Enter fills it in, Enter on a whole name runs it, and
 * Escape closes the menu. On a touch screen without a keyboard, whose on-screen keyboard has no
 * Shift for a new line, Enter starts a new line and the send button sends; commands are picked by
 * tapping them. */
function Composer({
  attachments,
  busy,
  running,
  answering,
  onSend,
  onStop,
  draft,
  autoFocus,
  voice,
  settingsOpen,
  onToggleSettings,
  context,
}: {
  /** The files attached to the message: picked, pasted or dropped. */
  attachments: ReturnType<typeof useAttachments>
  /** Sending waits. */
  busy: boolean
  /** A reply is on the way: what's sent is queued, and with nothing typed the send button stops
   * it instead. */
  running: boolean
  /** A call waits for approval: what's typed declines it, so the button sends it. */
  answering: boolean
  /** False keeps the text and the files. */
  onSend: (text: string, files: FileBlock[]) => boolean
  onStop: () => void
  /** Where the text is kept until it's sent: loaded when the composer opens, saved as it's typed. */
  draft?: DraftStore
  /** Whether it takes the focus as it opens. */
  autoFocus: boolean
  voice?: VoiceToggle
  /** Whether the settings bar is open; no settings button when undefined. */
  settingsOpen?: boolean
  onToggleSettings: () => void
  context: ContextSize | null
}) {
  const [text, setText] = useState('')
  const input = useRef<HTMLTextAreaElement>(null)
  const picker = useRef<HTMLInputElement>(null)
  const files = attachments.items.flatMap((item) => (item.file ? [item.file] : []))
  const uploading = attachments.items.some((item) => item.status === 'uploading')
  const failed = attachments.items.some((item) => item.status === 'failed')
  /** Sending waits for the uploads, and for the failed ones to be removed. */
  const held = uploading || failed
  const touch = useTouchOnly()
  const menuId = useId()
  /** The command picked in the menu, by its place among the ones that fit. */
  const [picked, setPicked] = useState(0)
  /** The text the menu was closed for with Escape; it opens again when the text changes. */
  const [dismissed, setDismissed] = useState<string | null>(null)
  // No commands while answering a call: what's typed then says what to do instead.
  const commands = answering || dismissed === text ? [] : matchCommands(text)
  const highlighted = commands.length > 0 ? commands[Math.min(picked, commands.length - 1)] : null

  // The draft: loaded once (unless the user started typing meanwhile), and saved a moment after
  // they stop typing, when they leave the session, or when the page is hidden or goes away (a
  // phone's app switched away from may never come back). The save outlives the page (see
  // `api.saveDraft`).
  const store = useRef(draft)
  useEffect(() => {
    store.current = draft
  })
  const unsaved = useRef<{ text: string | null; timer?: number }>({ text: null })
  const saveDraft = useCallback(() => {
    const waiting = unsaved.current
    window.clearTimeout(waiting.timer)
    if (waiting.text === null) return
    const text = waiting.text
    waiting.text = null
    store.current?.save(text).catch(() => {})
  }, [])
  const keep = (next: string) => {
    setText(next)
    const waiting = unsaved.current
    waiting.text = next
    window.clearTimeout(waiting.timer)
    waiting.timer = window.setTimeout(saveDraft, DRAFT_SAVE_MS)
  }
  useEffect(() => {
    let cancelled = false
    store.current?.load().then(
      (saved) => !cancelled && saved && setText((current) => (current === '' ? saved : current)),
      () => {},
    )
    const onHide = () => document.visibilityState === 'hidden' && saveDraft()
    document.addEventListener('visibilitychange', onHide)
    // Reloading, closing or leaving the page doesn't always hide it first (or unmount this).
    window.addEventListener('pagehide', saveDraft)
    return () => {
      cancelled = true
      document.removeEventListener('visibilitychange', onHide)
      window.removeEventListener('pagehide', saveDraft)
      saveDraft()
    }
  }, [saveDraft])

  useLayoutEffect(() => {
    const element = input.current
    if (!element) return
    element.style.height = 'auto'
    element.style.height = `${element.scrollHeight}px`
  }, [text])

  // The voice panel closed with the focus in it: it comes back to the button that opens it.
  const voiceButton = useRef<HTMLButtonElement>(null)
  const voiceOpen = voice?.open ?? false
  const voiceWasOpen = useRef(voiceOpen)
  useEffect(() => {
    const closed = voiceWasOpen.current && !voiceOpen
    voiceWasOpen.current = voiceOpen
    if (closed && document.activeElement === document.body) voiceButton.current?.focus()
  }, [voiceOpen])

  const send = () => {
    const message = text.trim()
    if ((!message && files.length === 0) || busy || held) return
    if (!onSend(message, files)) return
    // Sent: the draft goes at once.
    keep('')
    saveDraft()
    attachments.clear()
  }

  /** Fills in the command, ready for what it takes. */
  const complete = (name: string) => {
    keep(`/${name} `)
    setPicked(0)
    input.current?.focus()
  }

  return (
    <form
      className="chat-composer"
      onSubmit={(event) => {
        event.preventDefault()
        send()
      }}
      onClick={() => input.current?.focus()}
    >
      {highlighted && (
        <ul className="chat-commands" id={menuId} role="listbox" aria-label="Commands">
          {commands.map((command) => (
            <li
              key={command.name}
              id={`${menuId}-${command.name}`}
              role="option"
              aria-selected={command === highlighted}
              className="chat-command"
              // Picked without taking the focus from the text.
              onPointerDown={(event) => event.preventDefault()}
              onClick={(event) => {
                event.stopPropagation()
                complete(command.name)
              }}
            >
              <span className="chat-command-name">/{command.name}</span>
              {command.args && <span className="chat-command-args">{command.args}</span>}
              <span className="chat-command-description">{command.description}</span>
            </li>
          ))}
        </ul>
      )}
      <AttachmentChips items={attachments.items} onRemove={attachments.remove} />
      <Sparkle className="chat-composer-icon" aria-hidden />
      <textarea
        ref={input}
        className="chat-composer-input"
        rows={1}
        autoFocus={autoFocus}
        placeholder={
          answering
            ? 'Or say what to do instead…'
            : running
              ? 'Queue a message for when the reply is done…'
              : 'Ask the agent to change something, or type / for commands…'
        }
        aria-label="Message"
        enterKeyHint={touch ? 'enter' : 'send'}
        aria-autocomplete="list"
        aria-controls={highlighted ? menuId : undefined}
        aria-activedescendant={highlighted ? `${menuId}-${highlighted.name}` : undefined}
        value={text}
        onChange={(event) => {
          keep(event.target.value)
          setPicked(0)
        }}
        onPaste={(event) => {
          const pasted = event.clipboardData.files
          // Rich text (from a word processor or a spreadsheet) often comes with a picture of
          // itself too: it's pasted as text. An image copied from a page has no plain text.
          const types = event.clipboardData.types
          if (pasted.length === 0 || (types.includes('text/html') && types.includes('text/plain'))) return
          event.preventDefault()
          attachments.add(pasted)
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return
          if (highlighted) {
            const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0
            if (step) {
              event.preventDefault()
              const at = commands.indexOf(highlighted)
              setPicked((at + step + commands.length) % commands.length)
              return
            }
            if (event.key === 'Escape') {
              event.preventDefault()
              setDismissed(text)
              return
            }
            // Enter on a whole name runs the command; on part of one, fills it in.
            const enter = event.key === 'Enter' && !event.shiftKey && !touch
            if (event.key === 'Tab' || (enter && text !== `/${highlighted.name}`)) {
              event.preventDefault()
              complete(highlighted.name)
              return
            }
          }
          // On a touch screen Enter is the keyboard's only way to a new line.
          if (event.key === 'Enter' && !event.shiftKey && !touch) {
            event.preventDefault()
            send()
          }
        }}
      />
      <ContextMeter context={context} />
      <input
        ref={picker}
        type="file"
        multiple
        hidden
        onChange={(event) => {
          attachments.add(event.target.files ?? [])
          // The same file can be picked again.
          event.target.value = ''
        }}
      />
      <IconButton
        variant="ghost"
        size="sm"
        className="chat-attach-button"
        label="Attach files"
        icon={<Paperclip />}
        onClick={(event) => {
          event.stopPropagation()
          picker.current?.click()
        }}
      />
      {settingsOpen !== undefined && (
        <IconButton
          variant="ghost"
          size="sm"
          className={cx('chat-settings-button', settingsOpen && 'chat-settings-button--open')}
          label="Settings"
          icon={<SlidersHorizontal />}
          aria-expanded={settingsOpen}
          onClick={(event) => {
            event.stopPropagation()
            onToggleSettings()
          }}
        />
      )}
      {voice && (
        <IconButton
          ref={voiceButton}
          variant="ghost"
          size="sm"
          className={cx('chat-voice-button', voice.open && 'chat-voice-button--open')}
          label={voice.unavailable ?? 'Talk'}
          icon={<Mic />}
          aria-pressed={voice.open}
          // It still says why when it's tapped, as a touch screen shows no tooltip.
          aria-disabled={voice.unavailable !== null}
          onClick={(event) => {
            event.stopPropagation()
            // Kept first: opening it may make the session, which has a composer of its own.
            saveDraft()
            voice.onToggle(text, attachments.items.length)
          }}
        />
      )}
      {running && !text.trim() && attachments.items.length === 0 ? (
        <button
          type="button"
          className="chat-send"
          aria-label="Stop"
          title="Stop"
          // Like Send: the keyboard stays open.
          onPointerDown={(event) => event.preventDefault()}
          onClick={(event) => {
            event.stopPropagation()
            onStop()
          }}
        >
          <Square />
        </button>
      ) : (
        <button
          type="submit"
          className="chat-send"
          aria-label="Send"
          title={uploading ? 'Waiting for the files to upload' : failed ? 'Remove the files that failed first' : 'Send'}
          disabled={busy || held || (!text.trim() && files.length === 0)}
          // Tapped without taking the focus from the text, so a phone's keyboard stays open.
          onPointerDown={(event) => event.preventDefault()}
        >
          <ChevronRight />
        </button>
      )}
    </form>
  )
}

const SETTINGS_KEY = 'agent.settings-open'

/** The bar stays open or closed across sessions and visits, on this browser. */
function readSettingsOpen() {
  try {
    return localStorage.getItem(SETTINGS_KEY) === '1'
  } catch {
    return false
  }
}

function writeSettingsOpen(open: boolean) {
  try {
    localStorage.setItem(SETTINGS_KEY, open ? '1' : '0')
  } catch {
    // Only for this visit.
  }
}
