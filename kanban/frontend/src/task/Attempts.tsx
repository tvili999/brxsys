import { cx } from '@brxsys/ui-kit'
import type { KeyboardEvent } from 'react'
import type { RunStep } from '../api'
import { STEP_LOOKS } from './stepLooks'
import { placeForKey } from './tabs'
import { formatTime } from './times'

type Props = {
  attempts: RunStep[]
  shown: RunStep
  onPick: (attempt: RunStep) => void
  /** Of the panel they switch; each tab's own id is `<panel>-<step id>`. */
  panel: string
}

/** The times a step ran in a run, as tabs over the session of the one shown. */
export function Attempts({ attempts, shown, onPick, panel }: Props) {
  const at = attempts.findIndex((attempt) => attempt.id === shown.id)
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return
    const next = placeForKey(at, attempts.length, event.key)
    if (next === null) return
    event.preventDefault()
    if (next !== at) onPick(attempts[next])
    const tab = event.currentTarget.children[next]
    if (tab instanceof HTMLElement) tab.focus()
  }
  return (
    <div className="attempts">
      <span className="attempts-label" aria-hidden>
        Attempts
      </span>
      <div className="attempts-list" role="tablist" aria-label="Attempts" onKeyDown={onKeyDown}>
        {attempts.map((attempt, index) => {
          const { tone, label, Icon } = STEP_LOOKS[attempt.status]
          return (
            <button
              key={attempt.id}
              type="button"
              role="tab"
              id={`${panel}-${attempt.id}`}
              className="attempt"
              aria-selected={index === at}
              aria-controls={panel}
              tabIndex={index === at ? 0 : -1}
              onClick={() => onPick(attempt)}
            >
              <Icon className={cx('attempt-icon', `bx-tone-${tone}`)} aria-hidden />
              {index + 1} · {label} {formatTime(attempt.started_at ?? attempt.created_at)}
            </button>
          )
        })}
      </div>
    </div>
  )
}
