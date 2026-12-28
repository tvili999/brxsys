import { Button, Chip, ChipGroup, cx } from '@brxsys/ui-kit'
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Circle,
  Flag,
  FlagOff,
  Link2,
  LoaderCircle,
  MessageCircleQuestionMark,
  Paperclip,
  Pencil,
  Plus,
  Square,
  Trash2,
  X,
  Zap,
} from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useRef } from 'react'
import type { ActivityFilter } from './activity'
import type { Entry } from './entry'
import { KeepPlace } from './KeepPlace'
import type { Picked } from './shown'
import { formatMoment, formatTime } from './times'
import type { TaskActivity } from './useActivity'

const FILTERS: { of: ActivityFilter; name: string; none: string }[] = [
  { of: 'all', name: 'All', none: 'Nothing has happened yet.' },
  { of: 'moves', name: 'Moves', none: 'No moves yet.' },
  { of: 'runs', name: 'Pipeline runs', none: 'No pipeline has run yet.' },
  { of: 'edits', name: 'Edits', none: 'No edits yet.' },
]

const LOOKS = {
  created: { tone: 'neutral', Icon: Plus },
  moved: { tone: 'neutral', Icon: ArrowRight },
  movedOnFailure: { tone: 'rose', Icon: ArrowLeft },
  edited: { tone: 'neutral', Icon: Pencil },
  linked: { tone: 'neutral', Icon: Link2 },
  attached: { tone: 'neutral', Icon: Paperclip },
  deleted: { tone: 'neutral', Icon: Trash2 },
  started: { tone: 'accent', Icon: Zap },
  running: { tone: 'blue', Icon: LoaderCircle },
  waiting: { tone: 'peach', Icon: MessageCircleQuestionMark },
  succeeded: { tone: 'green', Icon: Check },
  failed: { tone: 'rose', Icon: X },
  stopped: { tone: 'neutral', Icon: Square },
  flagged: { tone: 'rose', Icon: Flag },
  unflagged: { tone: 'green', Icon: FlagOff },
  other: { tone: 'neutral', Icon: Circle },
} as const

type Props = { activity: TaskActivity; onPick: (picked: Picked) => void }

/** What happened to the task, newest first, by day. */
export function ActivityList({ activity, onPick }: Props) {
  const { filter, days, now, older, more } = activity
  return (
    <>
      <ChipGroup aria-label="Show">
        {FILTERS.map(({ of, name }) => (
          <Chip key={of} selected={filter === of} count={activity.count(of)} onClick={() => activity.pickFilter(of)}>
            {name}
          </Chip>
        ))}
      </ChipGroup>
      {days.length === 0 && (
        <p className="muted">{more ? 'Nothing among the latest events. There may be older ones.' : FILTERS.find(({ of }) => of === filter)?.none}</p>
      )}
      {/* Another filter's entries start from the top. */}
      <KeepPlace key={filter} className="activity-days" item=".activity-entry">
        {days.map(({ day, entries }) => (
          <section key={day} className="activity-day">
            <h3>{day}</h3>
            <ol>
              {entries.map((entry) => (
                <EntryItem key={entry.id} entry={entry} now={now} onPick={onPick} />
              ))}
            </ol>
          </section>
        ))}
      </KeepPlace>
      {(more || older !== 0) && <OlderButton activity={activity} />}
    </>
  )
}

function OlderButton({ activity: { loading, older, showOlder } }: Pick<Props, 'activity'>) {
  const button = useRef<HTMLButtonElement>(null)
  // It goes with the last entries it shows. Its focus then goes to the entry above it, so that the keyboard goes on from there.
  useLayoutEffect(() => {
    const own = button.current
    return () => {
      if (!own || document.activeElement !== own) return
      const panel = own.closest<HTMLElement>('[role=tabpanel]')
      const last = [...(panel?.querySelectorAll<HTMLElement>('.activity-entry') ?? [])].at(-1)
      if (last) last.tabIndex = -1
      ;(last ?? panel)?.focus({ preventScroll: true })
    }
  }, [])
  return (
    <Button ref={button} className="activity-older" aria-busy={loading} onClick={showOlder}>
      {loading ? 'Loading…' : older ? `Show ${older} older` : 'Show older'}
    </Button>
  )
}

function EntryItem({ entry, now, onPick }: { entry: Entry; now: Date; onPick: Props['onPick'] }) {
  const { tone, Icon } = LOOKS[entry.look]
  const { pick, session } = entry
  const through = session && `${session.pkg} session ${session.id}`
  return (
    <li className="activity-entry">
      <span className={cx('activity-icon', `bx-tone-${tone}`)} aria-hidden>
        <Icon />
      </span>
      <div className="activity-text">
        <p>
          <strong>{entry.who}</strong>
          {entry.text}
          {session && (
            <>
              {' through '}
              {session.mine ? (
                <a href={`/pages/${encodeURIComponent(session.pkg)}/#${session.id}`} target="_top">
                  {through}
                </a>
              ) : (
                through
              )}
            </>
          )}{' '}
          <time dateTime={entry.at} title={formatMoment(entry.at, now)}>
            · {formatTime(entry.at)}
          </time>
        </p>
        {pick && (
          <button type="button" className="activity-see" aria-label={`See in Execution: ${entry.who}`} onClick={() => onPick(pick)}>
            <ArrowRight aria-hidden />
            See in Execution
          </button>
        )}
      </div>
    </li>
  )
}
