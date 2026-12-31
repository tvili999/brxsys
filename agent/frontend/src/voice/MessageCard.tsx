import { Button, cx } from '@brxsys/ui-kit'
import { Check, Clock, Send, X } from '@brxsys/ui-kit/icons'
import type { ReactNode } from 'react'
import { Countdown } from './Countdown'
import type { Passed } from './threadItems'

const ENDS: Record<Exclude<Passed, 'waiting'>, { icon: ReactNode; text: string }> = {
  sent: { icon: <Check aria-hidden />, text: 'Sent' },
  queued: { icon: <Clock aria-hidden />, text: 'Sent, comes next' },
  stopped: { icon: <X aria-hidden />, text: 'Not sent' },
  left: { icon: <X aria-hidden />, text: 'Not sent, as the panel was closed' },
  failed: { icon: <X aria-hidden />, text: 'Not sent' },
}

/** What an answer passes on to the session, how far it got, and Cancel until it's sent. */
export function MessageCard({
  text,
  passed,
  error,
  sendsAt,
  skew,
  onCancel,
}: {
  text: string
  passed: Passed
  error?: string
  /** While it waits: when it's sent, or null while the user talks on. */
  sendsAt: number | null
  skew: number
  onCancel: () => void
}) {
  const isOff = passed === 'stopped' || passed === 'left' || passed === 'failed'
  return (
    <section className={cx('voice-message', isOff && 'voice-message--off')} aria-label="For the session">
      <p className="voice-message-text" dir="auto" tabIndex={0}>
        {text}
      </p>
      <footer>
        {passed === 'waiting' ? (
          <>
            <Send aria-hidden />
            <Countdown sendsAt={sendsAt} skew={skew} waiting="Waits while you talk" />
            <Button size="sm" onClick={onCancel}>
              Cancel
            </Button>
          </>
        ) : (
          <>
            {ENDS[passed].icon}
            <span>{error ? `${ENDS[passed].text}: ${error}` : ENDS[passed].text}</span>
          </>
        )}
      </footer>
    </section>
  )
}
