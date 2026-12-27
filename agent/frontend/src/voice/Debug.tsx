import { Button, copyText, cx, IconButton, useBackToClose } from '@brxsys/ui-kit'
import { ArrowLeft } from '@brxsys/ui-kit/icons'
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import type { Provider } from '../api'
import type { VoiceConversation } from './conversation'
import { Details } from './Details'
import { EventList, type EventListHandle } from './EventList'
import { entriesOf, liveEntries, seconds, startOf, withIgnored } from './log'
import { Timeline, type TimelineHandle } from './Timeline'
import './debug.css'

/** Under the kit's tablet breakpoint, or in a short frame, the view is a screen of its own (see debug.css). */
const COVERS = '(width < 960px), (height < 800px)'
const COPIED_MS = 2_000

function useCovers() {
  return useSyncExternalStore(
    (listener) => {
      const media = window.matchMedia(COVERS)
      media.addEventListener('change', listener)
      return () => media.removeEventListener('change', listener)
    },
    () => window.matchMedia(COVERS).matches,
  )
}

/**
 * The debug view of a voice conversation: how the voice was cut into text, each call of the model and
 * each action, as they happen, on a timeline and in a list, and all of the one selected. It's made
 * from the conversation's events alone, but for what's being said, which only this page knows yet.
 */
export function Debug({
  session,
  conversation,
  providers,
  onClose,
}: {
  session: number
  conversation: VoiceConversation
  providers: Provider[]
  onClose: () => void
}) {
  const view = useSyncExternalStore(conversation.subscribe, conversation.getView)
  const { state, events, complete, historyError, unsent, hearing, ignored, skew, ready } = view
  const loaded = complete && ready
  useEffect(() => void conversation.loadHistory(), [conversation])

  // Only made anew when an event comes, not at every word: there may be many.
  const stored = useMemo(() => (loaded ? entriesOf(events) : []), [events, loaded])
  const live = useMemo(
    () => (loaded ? liveEntries(stored, unsent, hearing, skew) : []),
    [loaded, stored, unsent, hearing, skew],
  )
  const entries = useMemo(
    () => (loaded ? withIgnored([...stored, ...live], ignored, skew) : []),
    [loaded, stored, live, ignored, skew],
  )
  const start = useMemo(() => startOf(entries), [entries])
  const texts = useMemo(() => {
    const running = Object.values(state.calls).map(({ id, text }) => [`event-${id}`, text] as const)
    return new Map<string, string>(running)
  }, [state.calls])
  const names = useMemo(() => {
    const names = new Map<string, string>()
    for (const { id, call } of stored) {
      if (!call) continue
      const { started, end } = call
      const provider = providers.find((provider) => provider.id === started.provider)
      const model = provider?.models.find((model) => model.id === started.model)?.name ?? started.model ?? ''
      const took = end?.kind === 'call_finished' ? seconds(Date.parse(end.at) - Date.parse(started.at)) : ''
      names.set(id, `${model} ${took}`.trim())
    }
    return names
  }, [stored, providers])

  const [selected, setSelected] = useState<string | null>(null)
  const entry = entries.find(({ id }) => id === selected)
  const deselect = () => setSelected(null)
  const timeline = useRef<TimelineHandle>(null)
  const list = useRef<EventListHandle>(null)
  const latest = useRef(entries)
  useEffect(() => {
    latest.current = entries
  })
  // What's selected in one is brought in sight in the other.
  useEffect(() => {
    const entry = latest.current.find(({ id }) => id === selected)
    if (!entry) return
    timeline.current?.show(entry)
    list.current?.show(entry.id)
  }, [selected])

  const [timelineFollows, setTimelineFollows] = useState(true)
  const [listFollows, setListFollows] = useState(true)

  const [copied, setCopied] = useState<'copied' | 'failed' | null>(null)
  useEffect(() => {
    if (!copied) return
    const timer = window.setTimeout(() => setCopied(null), COPIED_MS)
    return () => window.clearTimeout(timer)
  }, [copied])
  const copy = async () => setCopied((await copyText(JSON.stringify(events, null, 2))) ? 'copied' : 'failed')

  const section = useRef<HTMLElement>(null)
  const covers = useCovers()
  useBackToClose(covers, onClose)
  useBackToClose(covers && entry !== undefined, deselect)
  useEffect(() => {
    if (covers) section.current?.focus({ preventScroll: true })
  }, [covers])

  return (
    <section
      ref={section}
      className="voice-debug"
      aria-label="Debug view"
      tabIndex={-1}
      onKeyDown={(event) => {
        // Escape closes the details, then on small frames the view, before the panel.
        if (event.key !== 'Escape' || (!entry && !covers)) return
        event.preventDefault()
        if (entry) deselect()
        else onClose()
      }}
    >
      <header className="voice-debug-header">
        <IconButton className="voice-debug-back" label="Back to the panel" variant="ghost" icon={<ArrowLeft />} onClick={onClose} />
        <h3>Debug</h3>
        {loaded && !(timelineFollows && listFollows) && (
          <Button
            size="sm"
            variant="soft"
            onClick={() => {
              timeline.current?.resume()
              list.current?.resume()
            }}
          >
            Newest
          </Button>
        )}
        <span className="voice-debug-legend">waiting for text</span>
        <Button size="sm" variant="ghost" disabled={!loaded || events.length === 0} onClick={() => void copy()}>
          {copied === 'copied' ? 'Copied' : copied === 'failed' ? 'Couldn’t copy' : 'Copy log'}
        </Button>
      </header>
      {!loaded ? (
        <p className="voice-debug-note" role="status">
          {historyError === null ? (
            'Loading…'
          ) : (
            <>
              Couldn’t load what happened before: {historyError}
              <Button size="sm" onClick={() => void conversation.loadHistory()}>
                Try again
              </Button>
            </>
          )}
        </p>
      ) : entries.length === 0 ? (
        <p className="voice-debug-note">Nothing was said yet. What you say, and what comes of it, shows here.</p>
      ) : (
        <>
          <Timeline
            ref={timeline}
            entries={entries}
            names={names}
            start={start}
            skew={skew}
            selected={selected}
            onSelect={setSelected}
            onFollowing={setTimelineFollows}
          />
          <div className={cx('voice-debug-body', entry && 'voice-debug-body--details')}>
            <EventList
              ref={list}
              entries={entries}
              texts={texts}
              start={start}
              selected={selected}
              onSelect={setSelected}
              onFollowing={setListFollows}
            />
            {entry && (
              <Details
                session={session}
                entry={entry}
                text={texts.get(entry.id) ?? ''}
                start={start}
                providers={providers}
                onClose={deselect}
              />
            )}
          </div>
        </>
      )}
    </section>
  )
}
