import { Button, cx } from '@brxsys/ui-kit'
import { ChevronDown } from '@brxsys/ui-kit/icons'
import { useId, useState } from 'react'
import type { Fold } from '../api'
import { foldLabel } from './folds'
import { Markdown } from './Markdown'

/** The line that folded work is under, where the work was. Open, it has the note that the model got
 * instead, and the work shows after it, in its places. */
export function FoldLine({
  fold,
  open,
  running,
  onToggle,
  onUnfold,
}: {
  fold: Fold
  open: boolean
  /** A run goes on: it can't be unfolded meanwhile. */
  running: boolean
  onToggle: () => void
  onUnfold: () => Promise<void>
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const details = useId()
  const unfold = async () => {
    setBusy(true)
    setError(null)
    try {
      await onUnfold()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className={cx('chat-fold', open && 'chat-fold--open')}>
      <button
        type="button"
        className="chat-fold-toggle"
        aria-expanded={open}
        aria-controls={open ? details : undefined}
        onClick={onToggle}
      >
        {foldLabel(fold)}
        <ChevronDown aria-hidden />
      </button>
      {open && (
        <div className="chat-fold-details" id={details}>
          <p className="chat-fold-label">The agent’s note, which it has instead of the work below</p>
          <div className="chat-fold-note">
            <Markdown text={fold.note} />
          </div>
          <div className="chat-fold-actions">
            {fold.can_unfold ? (
              <>
                <Button size="sm" disabled={running || busy} onClick={() => void unfold()}>
                  Unfold
                </Button>
                <span>Gives the agent all of it again. It isn’t folded again, and the next answer takes longer.</span>
              </>
            ) : (
              <span>The conversation was compacted since, so it can’t be unfolded.</span>
            )}
          </div>
          {error && (
            <p className="chat-fold-error" role="alert">
              Couldn’t unfold it: {error}
            </p>
          )}
        </div>
      )}
    </div>
  )
}
