import { Banner, Button, cx, EmptyState } from '@brxsys/ui-kit'
import { KeyRound, RefreshCw } from '@brxsys/ui-kit/icons'
import { useEffect, useLayoutEffect, useRef, useSyncExternalStore } from 'react'
import { ConnectFrame } from './ConnectFrame'
import { useKeptRows } from './keptRows'
import { watch } from './near'
import { Loading, Notice } from './Notice'
import type { Known, Trouble } from './open'
import type { OpenProject } from './openProject'
import type { ReviewList, ReviewListState } from './reviewList'
import { ReviewRow } from './ReviewRow'
import { ReviewsBar } from './ReviewsBar'
import type { Filter } from './reviews'
import type { Tasks } from './tasks'

type ProjectReviewsProps = { project: OpenProject; list: ReviewList; provider: Known; tasks: Tasks; filter: Filter; onFilter: (filter: Filter) => void }

export function ProjectReviews({ project, list, provider, tasks, filter, onFilter }: ProjectReviewsProps) {
  const { rows, state } = useKeptRows(list)
  const found = useSyncExternalStore(tasks.subscribe, tasks.snapshot)
  const { reviews, step, trouble } = state

  const { state: listed, search } = filter
  const first = useRef(filter)
  useEffect(() => list.open(first.current), [list])
  useEffect(() => {
    first.current = { state: listed, search }
    list.filterBy(first.current)
  }, [list, listed, search])
  useLayoutEffect(() => {
    const { openedReview } = project
    const row = [...(rows.current?.children ?? [])].find((one) => (one as HTMLElement).dataset.address === openedReview)
    row?.querySelector('a')?.focus({ preventScroll: true })
    window.scrollTo(0, project.scrolledTo)
    return () => {
      project.scrolledTo = window.scrollY
    }
  }, [project, rows])

  const isConnecting = !reviews && trouble?.kind === 'connect'
  if (isConnecting && step === null) {
    return <ConnectFrame pkg={provider.pkg} name={provider.name} page={trouble.page} onConnected={() => project.retryAfterConnecting()} />
  }
  return (
    <section className="reviews" aria-label="Merge requests" aria-busy={step === 'loading'}>
      <ReviewsBar filter={filter} isLoading={step === 'loading' && reviews !== null} onFilter={onFilter} />
      {reviews && trouble && <OutOfDate trouble={trouble} isAsking={step !== null} onRetry={() => void list.refresh()} onConnect={() => list.dropForConnecting()} />}
      {!reviews && !trouble && <Loading what="Loading the merge requests" />}
      {!reviews && trouble && <NoList trouble={trouble} name={provider.name} onRetry={() => void list.retry()} />}
      {reviews?.length === 0 && <NoReviews filter={state.filter} />}
      {reviews && reviews.length > 0 && (
        <ul ref={rows} className={cx('review-list', step === 'loading' && 'review-list--old')}>
          {reviews.map((review) => (
            <ReviewRow key={review.url} review={review} project={project.address} tasks={found.get(review.url)} onOpen={project.rememberOpened} />
          ))}
        </ul>
      )}
      <More list={list} state={state} />
    </section>
  )
}

const NONE = { open: 'No open merge requests', merged: 'Nothing was merged yet', closed: 'No closed merge requests' }

function NoReviews({ filter: { state, search } }: { filter: Filter }) {
  if (!search) return <EmptyState className="notice" title={NONE[state]} description="They show up here by themselves." />
  return <EmptyState className="notice" title={`Nothing fits “${search}”`} description={`This is about the ${state} ones. The others may have it.`} />
}

function NoList({ trouble, name, onRetry }: { trouble: Trouble; name: string; onRetry: () => void }) {
  const said = 'said' in trouble ? trouble.said : ''
  if (trouble.kind === 'missing') return <Notice title="This project can’t be found" what={`${said} See whether the address is right.`} onRetry={onRetry} />
  if (trouble.kind === 'unreachable') return <Notice title={`${name} can’t be reached`} what={`${said} It’s asked again every 30 seconds.`} onRetry={onRetry} />
  return <Notice title="The merge requests didn’t load" what={said} onRetry={onRetry} />
}

function OutOfDate({ trouble, isAsking, onRetry, onConnect }: { trouble: Trouble; isAsking: boolean; onRetry: () => void; onConnect: () => void }) {
  if (trouble.kind === 'connect') {
    return (
      <Banner
        tone="peach"
        icon={<KeyRound />}
        title="Connect your account again"
        actions={
          <Button size="sm" onClick={onConnect}>
            Connect
          </Button>
        }
      >
        The list can’t be brought up to date without it.
      </Banner>
    )
  }
  return (
    <Banner
      title="The list can’t be brought up to date"
      actions={
        <Button size="sm" loading={isAsking} onClick={onRetry}>
          Try again
        </Button>
      }
    >
      {trouble.said}
    </Banner>
  )
}

function More({ list, state: { reviews, next, step, addingTrouble } }: { list: ReviewList; state: ReviewListState }) {
  const end = useRef<HTMLDivElement>(null)
  const hasMore = reviews !== null && next !== null
  const isReady = hasMore && step !== 'loading' && step !== 'adding' && !addingTrouble
  useEffect(() => {
    if (!isReady) return
    return watch(end.current!, (isNear) => {
      if (isNear) void list.addMore()
    })
  }, [list, isReady, next])
  if (!hasMore) return null
  return (
    <div ref={end} className="reviews-more">
      {addingTrouble ? (
        <>
          <span role="alert">{'said' in addingTrouble && addingTrouble.said ? addingTrouble.said : 'The next ones didn’t load.'}</span>
          <Button size="sm" icon={<RefreshCw />} onClick={() => void list.addMore()}>
            Try again
          </Button>
        </>
      ) : (
        <span className="bx-spinner" role="status" aria-label="Loading more" />
      )}
    </div>
  )
}
