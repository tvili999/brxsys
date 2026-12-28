import { afterBackEntries, Button, EmptyState } from '@brxsys/ui-kit'
import { ListTree } from '@brxsys/ui-kit/icons'
import { useCallback, useState, type ReactNode } from 'react'
import type { Files, Review } from './contract'
import { FileCard } from './FileCard'
import { FilesSheet } from './FilesSheet'
import { FileTree } from './FileTree'
import { Summary } from './Summary'
import { useFiles } from './useFiles'
import { useLayout } from './useLayout'

type ChangesViewProps = {
  review: Review
  files: Files
  providerName: string
  /** Whether to say the title, which a task has above. */
  titled: boolean
  /** Told on top, when there's something new. */
  news: ReactNode
}

/** A merge request: what it is on top, the tree of its files on the left, and their changes. */
export function ChangesView({ review, files, providerName, titled, news }: ChangesViewProps) {
  const { layout, small, phone, choose } = useLayout()
  const view = useFiles(files.files)
  const [sheet, setSheet] = useState(false)
  const closeSheet = useCallback(() => setSheet(false), [])
  const { items, folds, list, setFolded, pick } = view

  return (
    <div className="viewer">
      <Summary
        review={review}
        files={files}
        providerName={providerName}
        titled={titled}
        layout={small ? null : layout}
        onLayout={choose}
      />
      {news && <div className="viewer-news">{news}</div>}
      {items.length === 0 ? (
        <EmptyState title="No files changed" description="This merge request has no changes yet." />
      ) : (
        <div className="viewer-columns">
          {!phone && (
            <nav className="tree-panel" aria-label="Changed files">
              <FileTree view={view} onPick={pick} />
            </nav>
          )}
          <div className="viewer-changes">
            <div ref={list} className="file-list">
              {items.map((item) => (
                <FileCard
                  key={item.id}
                  item={item}
                  folded={folds.get(item.id) ?? item.startsFolded}
                  onFold={setFolded}
                  layout={layout}
                  oneNumber={small}
                  url={review.url}
                  providerName={providerName}
                />
              ))}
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
      )}
      {phone && items.length > 0 && (
        <>
          <div className="bottom-bar">
            <Button block icon={<ListTree />} onClick={() => setSheet(true)}>
              Files {items.length}
            </Button>
          </div>
          <FilesSheet open={sheet} onClose={closeSheet} count={items.length}>
            <FileTree
              view={view}
              onPick={(at) => {
                closeSheet()
                afterBackEntries(() => pick(at))
              }}
            />
          </FilesSheet>
        </>
      )}
    </div>
  )
}
