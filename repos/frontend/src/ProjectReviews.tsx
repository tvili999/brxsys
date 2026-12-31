import { cx, EmptyState } from '@brxsys/ui-kit'
import { useEffect, useLayoutEffect, useRef, useSyncExternalStore } from 'react'
import { ConnectFrame } from './ConnectFrame'
import { useKeptRows } from './keptRows'
import { MorePages, NothingLoaded, OutOfDate } from './ListTroubles'
import { Loading } from './Notice'
import type { Known } from './open'
import type { OpenProject } from './openProject'
import type { ReviewList } from './reviewList'
import { ReviewRow } from './ReviewRow'
import { ReviewsBar } from './ReviewsBar'
import type { Filter } from './reviews'
import type { Tasks } from './tasks'

type ProjectReviewsProps = { project: OpenProject; list: ReviewList; provider: Known; tasks: Tasks; filter: Filter; onFilter: (filter: Filter) => void }

export function ProjectReviews({ project, list, provider, tasks, filter, onFilter }: ProjectReviewsProps) {
  const { rows, state } = useKeptRows(list)
  const found = useSyncExternalStore(tasks.subscribe, tasks.snapshot)
  const { reviews, step, trouble, next, addingTrouble } = state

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
    return <ConnectFrame pkg={provider.pkg} name={provider.name} page={trouble.page} onConnected={() => project.retryAfterConnecting('reviews')} />
  }
  return (
    <section className="reviews" aria-label="Merge requests" aria-busy={step === 'loading'}>
      <ReviewsBar filter={filter} isLoading={step === 'loading' && reviews !== null} onFilter={onFilter} />
      {reviews && trouble && <OutOfDate what="list" trouble={trouble} isAsking={step !== null} onRetry={() => void list.refresh()} onConnect={() => list.dropForConnecting()} />}
      {!reviews && !trouble && <Loading what="Loading the merge requests" />}
      {!reviews && trouble && <NothingLoaded what="merge requests" trouble={trouble} name={provider.name} onRetry={() => void list.retry()} />}
      {reviews?.length === 0 && <NoReviews filter={state.filter} />}
      {reviews && reviews.length > 0 && (
        <ul ref={rows} className={cx('review-list', step === 'loading' && 'review-list--old')}>
          {reviews.map((review) => (
            <ReviewRow key={review.url} review={review} project={project.address} tasks={found.get(review.url)} onOpen={project.rememberOpened} />
          ))}
        </ul>
      )}
      {reviews && <MorePages next={next} isBusy={step === 'loading' || step === 'adding'} trouble={addingTrouble} onMore={() => void list.addMore()} />}
    </section>
  )
}

const NONE = { open: 'No open merge requests', merged: 'Nothing was merged yet', closed: 'No closed merge requests' }

function NoReviews({ filter: { state, search } }: { filter: Filter }) {
  if (!search) return <EmptyState className="notice" title={NONE[state]} description="They show up here by themselves." />
  return <EmptyState className="notice" title={`Nothing fits “${search}”`} description={`This is about the ${state} ones. The others may have it.`} />
}
