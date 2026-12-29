import { Button, IconButton, Pill } from '@brxsys/ui-kit'
import { ArrowLeft, ChevronRight, ExternalLink, Square, X } from '@brxsys/ui-kit/icons'
import { useEffect, useRef } from 'react'
import { api, subagentStatus, type Session, type SubagentState, type SubagentStatus } from '../api'
import { Conversation } from './Conversation'
import { statusLabel, statusTone } from './subagentState'
import { NO_RESULTS, useSessionRun } from './useSessionRun'

/**
 * A subagent's whole conversation, live, beside its parent's (over it on narrow frames): read
 * only, but its approvals are answered here. Its header names the parent and the subagent, says
 * how it goes, and offers Stop and opening it as a session of its own.
 */
export function SubagentPanel({
  session,
  parent,
  live,
  onClose,
  onOpenAsSession,
  onFail,
}: {
  session: Session
  parent: Session | undefined
  /** What the parent's run last told of it, while that run goes on. */
  live: SubagentState | undefined
  onClose: () => void
  onOpenAsSession: () => void
  onFail: (err: unknown) => void
}) {
  // The parent's run hears of it first; the list may be a few seconds old.
  const liveRunning = live?.status === 'running' || live?.status === 'waiting_for_approval'
  const running = session.running || liveRunning
  const { messages, error, hasMore, loadingOlder, olderError, loadOlder, run, outdated } = useSessionRun(session.id, {
    running,
    updatedAt: session.updated_at,
  })
  const following = run?.running ?? false
  // Its own run knows of its approval first, its parent's of the rest.
  const status: SubagentStatus = run?.approval
    ? 'waiting_for_approval'
    : (live?.status ?? (following ? 'running' : (subagentStatus(session) ?? 'running')))
  const over = status === 'done' || status === 'failed' || status === 'stopped'

  const panel = useRef<HTMLElement>(null)
  useEffect(() => {
    panel.current?.focus({ preventScroll: true })
  }, [session.id])

  return (
    <aside
      ref={panel}
      className="chat-panel"
      aria-label={`Subagent: ${session.title}`}
      tabIndex={-1}
    >
      <header className="chat-panel-header">
        <IconButton className="chat-panel-back" label="Back" variant="ghost" icon={<ArrowLeft />} onClick={onClose} />
        <div className="chat-panel-heading">
          <p className="chat-panel-path">
            {parent && (
              <>
                <span className="chat-panel-parent">{parent.title}</span>
                <ChevronRight aria-hidden />
              </>
            )}
            <span className="chat-panel-title">{session.title}</span>
          </p>
          <p className="chat-panel-meta">
            <Pill tone={statusTone(status)} dot>
              {statusLabel(status)}
            </Pill>
            <span className="chat-panel-model">
              {session.effort ? `${session.model} · ${session.effort}` : session.model}
            </span>
          </p>
        </div>
        <div className="chat-panel-actions">
          {!over && (
            <Button size="sm" variant="default" onClick={() => api.stop(session.id).catch(onFail)}>
              <Square aria-hidden />
              Stop
            </Button>
          )}
          <IconButton label="Open as session" variant="ghost" icon={<ExternalLink />} onClick={onOpenAsSession} />
          <IconButton className="chat-panel-close" label="Close" variant="ghost" icon={<X />} onClick={onClose} />
        </div>
      </header>
      <Conversation
        key={session.id}
        messages={messages}
        error={error}
        hasMore={hasMore}
        loadingOlder={loadingOlder}
        olderError={olderError}
        onLoadOlder={loadOlder}
        pending={null}
        reply={following ? (run?.reply ?? null) : null}
        replyKey={run?.replyKey}
        runError={outdated ? null : (run?.error ?? null)}
        running={following}
        compacting={!outdated && (run?.compacting ?? false)}
        compactError={outdated ? null : (run?.compactError ?? null)}
        approval={following ? (run?.approval ?? null) : null}
        liveResults={following ? (run?.results ?? NO_RESULTS) : NO_RESULTS}
        current={following ? (run?.current ?? null) : null}
        onSend={() => false}
        onStop={() => api.stop(session.id).catch(onFail)}
        onAnswer={(call, approve) => api.approve(session.id, call, approve).catch(onFail)}
        reconnecting={following && (run?.reconnecting ?? false)}
        context={session.context}
        parent={parent && { title: parent.title, onOpen: onClose }}
        readOnly
        revealApproval
      />
    </aside>
  )
}
