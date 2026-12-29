import { Avatar, Button, Chip, ChipGroup, EmptyState, Pill } from '@brxsys/ui-kit'
import { MessageSquare, Plus, RefreshCw } from '@brxsys/ui-kit/icons'
import { When } from './CommentView'
import type { Place } from './discussions'
import { excerpt } from './excerpt'
import { isOpen, listed, type Thing } from './grouped'
import { numbersOf } from './places'
import { Connect } from './SentNote'
import { StatePill } from './Thread'
import { splitPath } from './tree'
import { useDesk, useDraft, useDraftOf, useStatus, type TalkView } from './useDesk'

export type Filter = 'all' | 'open'

type CommentsListProps = {
  view: TalkView
  filter: Filter
  onFilter: (filter: Filter) => void
  /** The one that was gone to. */
  current: string | null
  onGo: (thing: Thing) => void
  onStart: () => void
}

/** All the discussions and drafts, to go to. */
export function CommentsList({ view, filter, onFilter, current, onGo, onStart }: CommentsListProps) {
  const { grouped, problem, loaded, whyNot, desk } = view
  const all = listed(grouped)
  const open = all.filter((thing) => isOpen(thing) || thing.draft)
  const shown = filter === 'open' ? open : all
  return (
    <div className="comments-list">
      {all.length > 0 && (
        <ChipGroup aria-label="Which comments">
          <Chip selected={filter === 'all'} count={all.length} onClick={() => onFilter('all')}>
            All
          </Chip>
          <Chip selected={filter === 'open'} count={open.length} onClick={() => onFilter('open')}>
            Open
          </Chip>
        </ChipGroup>
      )}
      {problem && (
        <div className="comments-problem" role="status">
          <span>
            {loaded ? 'New comments can’t be seen now.' : 'The comments can’t be shown.'} {problem.said}
          </span>
          {problem.connect ? (
            <Connect page={problem.connect} />
          ) : (
            <Button size="sm" icon={<RefreshCw />} onClick={() => void desk.talk.refresh()}>
              Try again
            </Button>
          )}
        </div>
      )}
      {!loaded && !problem && <span className="bx-spinner" role="status" aria-label="Loading the comments" />}
      {shown.length > 0 && (
        <ul className="comments-rows">
          {shown.map((thing) => (
            <li key={thing.id}>
              <Row thing={thing} current={thing.id === current || thing.id === desk.writing} onGo={onGo} />
            </li>
          ))}
        </ul>
      )}
      {loaded && shown.length === 0 && (
        <EmptyState
          icon={<MessageSquare />}
          title={all.length ? 'Nothing is open' : 'No comments yet'}
          description={!all.length && desk.mayComment ? 'Pick a line’s number in the changes to comment on it.' : undefined}
        />
      )}
      {desk.mayComment && (
        <Button variant="ghost" size="sm" className="comments-start" icon={<Plus />} onClick={onStart}>
          Comment on the whole MR
        </Button>
      )}
      {whyNot && <p className="comments-why">{whyNot}</p>}
    </div>
  )
}

function Row({ thing, current, onGo }: { thing: Thing; current: boolean; onGo: (thing: Thing) => void }) {
  const { me } = useDesk()
  const { discussion } = thing
  const draft = useDraft(thing.id)
  const status = useStatus(draft)
  const reply = useDraftOf('reply', discussion?.id ?? '')
  const replies = (discussion?.comments.length ?? 1) - 1
  const first = discussion?.comments[0]
  const author = first?.author || me || '?'
  return (
    <button type="button" className="comments-row" aria-current={current || undefined} onClick={() => onGo(thing)}>
      <span className="comments-row-top">
        <PlaceLabel place={thing.place} />
        {discussion && thing.spot.kind !== 'lines' && discussion.outdated && <Pill className="small-pill">Outdated</Pill>}
        {(draft || reply?.body.trim()) && (
          <Pill tone={status && status.kind !== 'sending' && status.kind !== 'looking' ? 'rose' : 'accent'} className="small-pill">
            {!status ? 'Draft' : status.kind === 'sending' || status.kind === 'looking' ? 'Sending' : 'Not sent'}
          </Pill>
        )}
        {discussion && <StatePill discussion={discussion} />}
      </span>
      <span className="comments-row-who">
        <Avatar name={author} size={18} shape="circle" aria-hidden />
        <strong>{author}</strong>
        <span className="comment-when">{first ? <When at={first.created_at} /> : 'now'}</span>
      </span>
      <span className="comments-row-text">
        {excerpt(first?.body ?? draft?.body ?? '')}
        {replies > 0 && ` · ${replies} ${replies === 1 ? 'reply' : 'replies'}`}
      </span>
    </button>
  )
}

function PlaceLabel({ place }: { place: Place | null }) {
  if (!place) return <span className="comments-place">Whole MR</span>
  const [folder, name] = splitPath(place.new_path)
  return (
    <span className="comments-place file-path" title={place.new_path}>
      <span className="file-folder">{folder}</span>
      <span className="file-name">{name}</span>
      {place.lines && <span>:{numbersOf(place.lines)}</span>}
    </span>
  )
}
