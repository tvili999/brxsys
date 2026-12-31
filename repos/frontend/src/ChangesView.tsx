import { afterBackEntries, Button, EmptyState } from '@brxsys/ui-kit'
import { ArrowDownToLine } from '@brxsys/ui-kit/icons'
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { flushSync } from 'react-dom'
import { ApartCard } from './ApartCard'
import { BottomBar } from './BottomBar'
import { CommentsList, type Filter } from './CommentsList'
import { CommitBar, CommitNotes } from './CommitBar'
import { CommitCard } from './CommitCard'
import { CommitChanges } from './CommitChanges'
import { CommitList } from './CommitList'
import type { Files, Review } from './contract'
import { FileCards } from './FileCards'
import { FilesSheet } from './FilesSheet'
import { FileTree } from './FileTree'
import { listed, type Thing } from './grouped'
import { useKeptPlace } from './keepPlace'
import { MergeDialog } from './MergeDialog'
import { Loading } from './Notice'
import type { Known } from './open'
import { system } from './session'
import { PanelSwitch, SidePanel, type Panel } from './SidePanel'
import { Summary } from './Summary'
import { useCommits } from './useCommits'
import { DeskContext, useTalk } from './useDesk'
import { scrollToElement, useFiles } from './useFiles'
import { useLayout } from './useLayout'
import { useMerging } from './useMerging'
import { WriteSheet, type News } from './WriteSheet'

type ChangesViewProps = {
  review: Review
  files: Files
  provider: Known
  address: string
  commit: string | null
  onCommit: (commit: string | null) => void
  /** Shows the provider's page to connect an account. */
  onConnect: (provider: Known, page: string) => void
  /** Whether to say the title, which a task has above. */
  titled: boolean
  beside?: ReactNode
  /** Told on top, and where a phone hides that. */
  news: News | null
  lookAgain: () => void
  showNewer: () => void
}

/** A merge request: what it is on top, its files and comments on the left, and the changes. */
export function ChangesView({ review, files, provider, address, commit, onCommit, onConnect, titled, beside, news, lookAgain, showNewer }: ChangesViewProps) {
  const providerName = provider.name || provider.pkg
  const { layout, small, phone, choose } = useLayout()
  const at = useMemo(() => ({ system, provider, address }), [provider, address])
  const commits = useCommits({ at, version: review.version, picked: commit, onPick: onCommit })
  const { shown } = commits
  const showsAll = shown.kind === 'all' || shown.kind === 'gone'
  const view = useFiles(files.files, showsAll)
  const { items, pick, reveal } = view
  const connect = useCallback((page: string) => onConnect(provider, page), [onConnect, provider])
  const talk = useTalk({ at, review, items, connect, sheet: phone })
  const { desk, grouped } = talk
  const merging = useMerging({ at, review, knowsOfNewer: news !== null, lookAgain, showNewer })
  useKeptPlace()

  const [panel, setPanel] = useState<Panel>('files')
  const [sheet, setSheet] = useState(false)
  const closeSheet = useCallback(() => setSheet(false), [])
  const [filter, setFilter] = useState<Filter>('all')
  const [current, setCurrent] = useState<string | null>(null)
  const [apart, setApart] = useState(false)
  const writing = desk.writing === null ? undefined : grouped.all.find(({ id }) => id === desk.writing)

  const { fold, write } = desk
  const go = useCallback(
    (thing: Thing) => {
      setCurrent(thing.id)
      if (thing.spot.kind === 'apart') setApart(true)
      if (thing.discussion) fold(thing.id, false)
      else if (!thing.draft?.sent) write(thing.id)
      reveal(thing.spot.kind === 'apart' ? null : thing.spot.file, `${thing.discussion ? 'thread' : 'draft'}:${thing.id}`)
    },
    [fold, write, reveal],
  )
  /** Runs it once the sheet is closed, if it was open. */
  const leaving = (then: () => void) => {
    closeSheet()
    afterBackEntries(then)
  }
  const pickCommit = (picked: string | null) => {
    flushSync(() => {
      commits.close()
      if (phone) write(null)
    })
    afterBackEntries(() => commits.pick(picked))
  }
  const top = useKeptInSight(shown.kind === 'commit' ? shown.commit.id : shown.kind)

  const startWhole = () => {
    setApart(true)
    const id = talk.begin(null)
    setCurrent(id)
    if (!phone) reveal(null, `draft:${id}`)
  }

  const count = talk.has ? listed(grouped).length : null
  const head = <PanelSwitch panel={panel} files={items.length} comments={count} onPanel={setPanel} />
  const inPanel = (then: (act: () => void) => void) =>
    panel === 'files' ? (
      <FileTree view={view} talks={grouped.files} onPick={(file) => then(() => pick(file))} />
    ) : (
      <CommentsList
        view={talk}
        filter={filter}
        onFilter={setFilter}
        current={current}
        onGo={(thing) => then(() => go(thing))}
        onStart={() => then(startWhole)}
      />
    )
  const open = (which: Panel) => {
    setPanel(which)
    setSheet(true)
  }

  const commitsPart = commits.oldestFirst && { count: commits.oldestFirst.length, onOpen: commits.open }

  return (
    <DeskContext value={desk}>
      <div className="viewer">
        <Summary
          review={review}
          files={showsAll ? files : null}
          providerName={providerName}
          merging={merging}
          small={small}
          titled={titled}
          beside={beside}
          layout={small ? null : layout}
          onLayout={choose}
        />
        {showsAll && talk.whyNot && <p className="viewer-why">{talk.whyNot}</p>}
        {news && (
          <div className="viewer-news">
            <Button size="sm" variant="soft" icon={<ArrowDownToLine />} loading={news.coming} onClick={news.show}>
              Show the new changes
            </Button>
          </div>
        )}
        {commits.has && (
          <div ref={top} className="commit-top">
            <CommitBar view={{ ...commits, pick: pickCommit }} popover={!phone} />
            {shown.kind === 'commit' && <CommitCard key={shown.commit.id} commit={shown.commit} base={desk.base} />}
          </div>
        )}
        {commits.has && <CommitNotes view={commits} />}
        {shown.kind === 'waiting' && <Loading what="Loading the commits" />}
        {shown.kind === 'commit' && (
          <CommitChanges
            key={shown.commit.id}
            found={commits.files}
            onRetry={commits.openFilesAgain}
            frame={{ layout, small, phone, url: review.url, providerName, commitsPart }}
          />
        )}
        {showsAll && (
          <div className="viewer-columns">
            {!phone && (
              <SidePanel panel={panel} head={head}>
                {inPanel((act) => act())}
              </SidePanel>
            )}
            <div className="viewer-changes">
              <ApartCard things={grouped.apart} open={apart} onOpen={setApart} />
              <FileCards
                view={view}
                files={files}
                layout={layout}
                oneNumber={small}
                url={review.url}
                providerName={providerName}
                talks={grouped.files}
                writing={writing?.spot ?? null}
                onPick={desk.mayComment ? talk.pick : null}
                onGo={go}
                whenNone={<EmptyState title="No files changed" description="This merge request has no changes yet." />}
              />
            </div>
          </div>
        )}
        {phone && showsAll && (
          <>
            <BottomBar
              files={{ count: items.length, onOpen: () => open('files') }}
              comments={count === null ? null : { count, onOpen: () => open('comments') }}
              commits={commitsPart}
            />
            <FilesSheet open={sheet} onClose={closeSheet} title={count === null ? `Files ${items.length}` : head}>
              {inPanel(leaving)}
            </FilesSheet>
            {writing && !writing.draft?.sent && <WriteSheet thing={writing} items={items} news={news} />}
          </>
        )}
        <MergeDialog view={merging} review={review} commits={commits.oldestFirst?.length ?? null} drafts={desk.drafts} service={providerName} />
        {phone && commits.oldestFirst && (
          <FilesSheet open={commits.isOpen} onClose={commits.close} title="Commits">
            <CommitList oldestFirst={commits.oldestFirst} picked={shown.kind === 'commit' ? shown.commit.id : null} onPick={pickCommit} />
          </FilesSheet>
        )}
      </div>
    </DeskContext>
  )
}

function useKeptInSight(shown: string) {
  const top = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    if (top.current && top.current.getBoundingClientRect().top < 0) scrollToElement(top.current)
  }, [shown])
  return top
}
