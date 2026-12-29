import { afterBackEntries, Button, EmptyState } from '@brxsys/ui-kit'
import { ArrowDownToLine, ListTree, MessageSquare } from '@brxsys/ui-kit/icons'
import { useCallback, useMemo, useState } from 'react'
import { ApartCard } from './ApartCard'
import { CommentsList, type Filter } from './CommentsList'
import type { Files, Review } from './contract'
import { FileCard } from './FileCard'
import { FilesSheet } from './FilesSheet'
import { FileTree } from './FileTree'
import { listed, type Thing } from './grouped'
import { useKeptPlace } from './keepPlace'
import type { Known } from './open'
import { system } from './session'
import { PanelSwitch, SidePanel, type Panel } from './SidePanel'
import { Summary } from './Summary'
import { DeskContext, useTalk } from './useDesk'
import { useFiles } from './useFiles'
import { useLayout } from './useLayout'
import { WriteSheet, type News } from './WriteSheet'

type ChangesViewProps = {
  review: Review
  files: Files
  provider: Known
  address: string
  /** Shows the provider's page to connect an account. */
  onConnect: (provider: Known, page: string) => void
  /** Whether to say the title, which a task has above. */
  titled: boolean
  /** Told on top, and where a phone hides that. */
  news: News | null
}

/** A merge request: what it is on top, its files and comments on the left, and the changes. */
export function ChangesView({ review, files, provider, address, onConnect, titled, news }: ChangesViewProps) {
  const providerName = provider.name || provider.pkg
  const { layout, small, phone, choose } = useLayout()
  const view = useFiles(files.files)
  const { items, folds, list, setFolded, pick, reveal } = view
  const at = useMemo(() => ({ system, provider, address }), [provider, address])
  const connect = useCallback((page: string) => onConnect(provider, page), [onConnect, provider])
  const talk = useTalk({ at, review, items, connect, sheet: phone })
  const { desk, grouped } = talk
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

  return (
    <DeskContext value={desk}>
      <div className="viewer">
        <Summary
          review={review}
          files={files}
          providerName={providerName}
          titled={titled}
          layout={small ? null : layout}
          onLayout={choose}
        />
        {talk.whyNot && <p className="viewer-why">{talk.whyNot}</p>}
        {news && (
          <div className="viewer-news">
            <Button size="sm" variant="soft" icon={<ArrowDownToLine />} loading={news.coming} onClick={news.show}>
              Show the new changes
            </Button>
          </div>
        )}
        <div className="viewer-columns">
          {!phone && (
            <SidePanel panel={panel} head={head}>
              {inPanel((act) => act())}
            </SidePanel>
          )}
          <div className="viewer-changes">
            <ApartCard things={grouped.apart} open={apart} onOpen={setApart} />
            {items.length === 0 && <EmptyState title="No files changed" description="This merge request has no changes yet." />}
            <div ref={list} className="file-list">
              {items.map((item, at) => {
                const spot = writing?.spot.kind === 'lines' && writing.spot.file === at ? writing.spot : null
                return (
                  <FileCard
                    key={item.id}
                    item={item}
                    folded={folds.get(item.id) ?? item.startsFolded}
                    onFold={setFolded}
                    layout={layout}
                    oneNumber={small}
                    url={review.url}
                    providerName={providerName}
                    talk={grouped.files[at]}
                    from={spot && spot.from}
                    to={spot && spot.to}
                    onPick={desk.mayComment ? talk.pick : null}
                    onGo={go}
                  />
                )
              })}
            </div>
            {files.incomplete && (
              <p className="viewer-more">
                There are more files than can be shown here.{' '}
                <a href={review.url} target="_blank" rel="noreferrer">
                  Open in {providerName}
                </a>
              </p>
            )}
          </div>
        </div>
        {phone && (
          <>
            <div className="bottom-bar">
              <Button block icon={<ListTree />} onClick={() => open('files')}>
                Files {items.length}
              </Button>
              {count !== null && (
                <Button block icon={<MessageSquare />} onClick={() => open('comments')}>
                  Comments {count}
                </Button>
              )}
            </div>
            <FilesSheet open={sheet} onClose={closeSheet} title={count === null ? `Files ${items.length}` : head}>
              {inPanel(leaving)}
            </FilesSheet>
            {writing && !writing.draft?.sent && <WriteSheet thing={writing} items={items} news={news} />}
          </>
        )}
      </div>
    </DeskContext>
  )
}
