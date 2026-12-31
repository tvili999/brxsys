import { Button, cx, EmptyState } from '@brxsys/ui-kit'
import { useEffect, useMemo, useRef, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react'
import { ConnectFrame } from './ConnectFrame'
import type { Graph, GraphState } from './graph'
import { GraphBar } from './GraphBar'
import { GraphCommit, GraphCommitSheet } from './GraphCommit'
import { widthOf, type Sizes } from './graphDrawing'
import { GraphLanes } from './GraphLanes'
import { heightOf, topOf } from './graphPlaces'
import { GraphRow } from './GraphRow'
import { lanesOf } from './lanes'
import { MorePages, NothingLoaded, OutOfDate } from './ListTroubles'
import { Measured } from './Measured'
import { Loading } from './Notice'
import type { Known } from './open'
import type { OpenProject } from './openProject'
import type { ProjectCommits } from './projectCommits'
import { useGraphRows, type GraphRows } from './useGraphRows'
import { useLayout } from './useLayout'

type Look = { sizes: Sizes; leastPx: number; mostPx: number; chips: number }

const DESKTOP: Look = { sizes: { rowPx: 36, lanePx: 18, sidePx: 22 }, leastPx: 92, mostPx: 260, chips: 2 }
const TABLET: Look = { sizes: { rowPx: 40, lanePx: 18, sidePx: 16 }, leastPx: 68, mostPx: 160, chips: 2 }
const PHONE: Look = { sizes: { rowPx: 54, lanePx: 14, sidePx: 16 }, leastPx: 32, mostPx: 102, chips: 1 }

type ProjectGraphProps = {
  project: OpenProject
  graph: Graph
  commits: ProjectCommits
  provider: Known
  branch: string | null
  onBranch: (branch: string | null) => void
}

export function ProjectGraph({ project, graph, commits, provider, branch, onBranch }: ProjectGraphProps) {
  const { small, phone } = useLayout()
  const look = phone ? PHONE : small ? TABLET : DESKTOP
  const view = useGraphRows(graph, look.sizes, !phone)
  const { state, rows } = view
  const { step, trouble, opened, refs } = state

  const first = useRef(branch)
  useEffect(() => graph.open(first.current), [graph])
  useEffect(() => {
    first.current = branch
    graph.pick(branch)
  }, [graph, branch])

  if (!state.rows && trouble?.kind === 'connect' && step === null) {
    return <ConnectFrame pkg={provider.pkg} name={provider.name} page={trouble.page} onConnected={() => project.retryAfterConnecting('graph')} />
  }
  const openedCommit = opened === null ? null : (rows.find(({ commit }) => commit.id === opened) ?? null)
  const isAt = { project: project.address, commits, reviews: state.reviews }
  return (
    <section className="reviews" aria-label="Graph" aria-busy={step === 'loading'}>
      <GraphBar graph={graph} state={state} branch={branch} onBranch={onBranch} />
      {state.rows && trouble && (
        <OutOfDate what="graph" trouble={trouble} isAsking={step !== null} onRetry={() => void graph.refresh()} onConnect={() => graph.dropForConnecting()} />
      )}
      {!state.rows && !trouble && <Loading what="Loading the commits" />}
      {!state.rows && trouble && <NothingLoaded what="commits" trouble={trouble} name={provider.name} onRetry={() => void graph.retry()} />}
      {state.rows?.length === 0 && state.next === null && <NoCommits state={state} onAll={() => onBranch(null)} />}
      {rows.length > 0 && <Rows view={view} look={look} project={project.address} isOld={step === 'loading'} renderOpened={(row) => <GraphCommit row={row} {...isAt} small={small} />} />}
      {refs && <MorePages next={state.next} isBusy={step === 'loading' || step === 'adding'} trouble={state.addingTrouble} onMore={() => void graph.addMore()} />}
      {phone && <GraphCommitSheet row={openedCommit} {...isAt} onClose={graph.close} />}
    </section>
  )
}

function NoCommits({ state: { refs, branch }, onAll }: { state: GraphState; onAll: () => void }) {
  if (refs?.all.length === 0) return <EmptyState className="notice" title="No commits yet" description="They show up here by themselves." />
  return (
    <EmptyState
      className="notice"
      title={branch === null ? 'No commits' : `There’s no branch “${branch}”`}
      description={branch === null ? undefined : 'It may have been merged and deleted.'}
      action={
        branch !== null && (
          <Button size="sm" onClick={onAll}>
            Show all branches
          </Button>
        )
      }
    />
  )
}

type RowsProps = { view: GraphRows; look: Look; project: string; isOld: boolean; renderOpened: (row: GraphRows['rows'][number]) => ReactNode }

function Rows({ view, look: { sizes, leastPx, mostPx, chips }, project, isOld, renderOpened }: RowsProps) {
  const { list, state, rows, places, shown, range, activeAt, step, toggle, close, measure } = view
  const { search, reviews, opened } = state
  const lanes = useMemo(() => rows.reduce((most, row) => Math.max(most, lanesOf(row)), 1), [rows])
  const found = useMemo(() => new Set(search.matches), [search.matches])
  const wholePx = widthOf(sizes, lanes)
  const seenPx = Math.min(Math.max(wholePx, leastPx), mostPx)
  const currentAt = search.current === null ? -1 : rows.findIndex(({ commit }) => commit.id === search.current)

  useEffect(() => {
    if (places.openedAt < 0) return
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented) close()
    }
    document.addEventListener('keydown', onKeyDown)
    return () => document.removeEventListener('keydown', onKeyDown)
  }, [places.openedAt, close])

  const onKeyDown = (event: KeyboardEvent) => {
    const by = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : null
    if (by === null || event.altKey || event.ctrlKey || event.metaKey || !(event.target as Element).matches('.graph-title')) return
    event.preventDefault()
    step(by)
  }
  return (
    <div className={cx('graph', isOld && 'review-list--old')} style={{ '--lanes': `${seenPx}px`, '--row': `${sizes.rowPx}px` } as CSSProperties}>
      <div className="graph-head" aria-hidden>
        <span>Graph</span>
        <span>Commit</span>
        <span>Author</span>
        <span>Date</span>
        <span>Hash</span>
      </div>
      <div ref={list} className="graph-body" onKeyDown={onKeyDown}>
        <ol className="graph-rows" aria-label="Commits" style={{ height: heightOf(places) }}>
          {shown.map((index) => {
            const row = rows[index]
            const { id } = row.commit
            return (
              <GraphRow
                key={id}
                row={row}
                top={topOf(places, index)}
                number={index + 1}
                project={project}
                reviews={reviews}
                chips={chips}
                isActive={index === activeAt}
                isOpened={id === opened}
                mark={id === search.current ? 'current' : found.has(id) ? 'found' : null}
                onToggle={toggle}
              >
                {index === places.openedAt && <Measured onHeight={measure}>{renderOpened(row)}</Measured>}
              </GraphRow>
            )
          })}
        </ol>
        <GraphLanes rows={rows} places={places} range={range} sizes={sizes} seenPx={seenPx} wholePx={wholePx} lookingAt={currentAt < 0 ? activeAt : currentAt} onPick={toggle} />
      </div>
    </div>
  )
}
