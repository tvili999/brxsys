import { Button, cx } from '@brxsys/ui-kit'
import { useEffect, useLayoutEffect, useRef } from 'react'
import type { VoiceConversation, VoiceView } from './conversation'
import { useFollow } from './follow'
import { MessageCard } from './MessageCard'
import { splitReply } from './state'
import type { ThreadItem } from './threadItems'

/** How far the pointer may move in a tap, in px. */
const TAP_PX = 8
/** How close to the top what was said before is loaded, in px. */
const OLDER_PX = 400

/** Whether text is selected, such as by the click that just ended. */
const hasSelection = () => window.getSelection()?.isCollapsed === false

/** What was said and answered, oldest first, down to what's being said now. A tap on it interrupts the
 * answer that's read. */
export function Thread({
  conversation,
  view,
  items,
  covered,
}: {
  conversation: VoiceConversation
  view: VoiceView
  items: readonly ThreadItem[]
  /** The draft is over it. */
  covered: boolean
}) {
  const { state, unsent, interim, pending, speaking, paused, older } = view
  const { scroller, content, follow } = useFollow(items.at(0)?.id)

  // While it speaks, speech without words may be its own voice.
  const now = interim || (pending && (!speaking || paused) ? '…' : '')
  const answering = state.calls.reply?.text
  const onItsWay = unsent.map(({ text }) => text).join(' ')
  const last = items.at(-1)
  // The words go on in the bubble of those before, unless there's an answer in between.
  const goesOn = !answering && last?.kind === 'said' ? last : null
  const rest = goesOn ? items.slice(0, -1) : items

  useLayoutEffect(follow, [follow, items, answering, onItsWay, now])

  const hasOlder = conversation.hasOlder(view)
  const loadIfNear = () => {
    const element = scroller.current
    if (!element || element.clientHeight === 0 || !hasOlder || older.loading || older.error) return
    if (element.scrollTop < OLDER_PX) void conversation.loadOlder()
  }
  useEffect(loadIfNear)

  const pressed = useRef({ x: 0, y: 0 })
  return (
    <div
      ref={scroller}
      className={cx('voice-thread', speaking && 'voice-thread--speaking')}
      role="log"
      aria-label="Conversation"
      aria-live="polite"
      tabIndex={0}
      inert={covered}
      onScroll={loadIfNear}
      // For the keyboard, there's the button in the footer.
      onPointerDown={({ clientX, clientY }) => (pressed.current = { x: clientX, y: clientY })}
      onClick={({ clientX, clientY, target }) => {
        const { x, y } = pressed.current
        // Selecting text ends with a click too, and loses the selection when more of it comes.
        const moved = Math.hypot(clientX - x, clientY - y) > TAP_PX
        if (speaking && !moved && !hasSelection() && !(target as Element).closest('button')) conversation.interrupt()
      }}
    >
      <div ref={content} className="voice-thread-content">
        {hasOlder && (
          <p className="voice-older">
            {older.error ? (
              <>
                Couldn’t load what was said before.
                <Button size="sm" variant="ghost" onClick={() => void conversation.loadOlder()}>
                  Try again
                </Button>
              </>
            ) : (
              'Loading what was said before…'
            )}
          </p>
        )}
        {rest.map((item) =>
          item.kind === 'said' ? (
            <p key={item.id} className="voice-said" dir="auto" aria-live="off">
              {item.text}
            </p>
          ) : item.kind === 'answer' ? (
            // What's loaded from before isn't news.
            <Answer key={item.id} text={item.text} quiet={item.id < view.events[0]?.id} />
          ) : item.kind === 'ignored' ? (
            <button
              key={item.id}
              type="button"
              className="voice-ignored"
              title="Tap if it was for brx"
              onClick={() => conversation.forMe(item.call)}
            >
              Not for brx
              <span dir="auto">{item.text}</span>
              <span className="bx-visually-hidden">. It was, answer it</span>
            </button>
          ) : item.kind === 'message' ? (
            <MessageCard
              key={item.id}
              text={item.text}
              passed={item.passed}
              error={item.error}
              sendsAt={state.action?.sendsAt ?? null}
              skew={view.skew}
              onCancel={() => conversation.cancelAction()}
            />
          ) : (
            <p key={item.id} className="voice-sent">
              Draft sent
            </p>
          ),
        )}
        {answering && state.calls.reply && <Answer key={state.calls.reply.id} text={answering} />}
        {(goesOn || onItsWay || now) && (
          <p
            key={goesOn?.id ?? 'now'}
            className={cx('voice-said', !goesOn && !onItsWay && 'voice-said--now')}
            dir="auto"
            aria-live="off"
          >
            {[goesOn?.text, onItsWay].filter(Boolean).join(' ')}
            {now && (
              <span className="voice-interim">
                {(goesOn || onItsWay) && ' '}
                {now === '…' ? <span aria-label="Speech is being recognized">…</span> : now}
              </span>
            )}
          </p>
        )}
      </div>
    </div>
  )
}

function Answer({ text, quiet = false }: { text: string; quiet?: boolean }) {
  const reply = splitReply(text)
  if (!reply.text && reply.questions.length === 0) return null
  return (
    <div className="voice-answer" aria-live={quiet ? 'off' : undefined}>
      {reply.text &&
        reply.text.split('\n').map((line, index) => (
          <p key={index} dir="auto">
            {line}
          </p>
        ))}
      {reply.questions.length > 0 && (
        <ul>
          {reply.questions.map((question, index) => (
            <li key={index} dir="auto">
              {question}
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
