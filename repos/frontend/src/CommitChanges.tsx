import { afterBackEntries, EmptyState } from '@brxsys/ui-kit'
import { useEffect, useState } from 'react'
import { BottomBar, type BottomBarPart } from './BottomBar'
import type { CommitFiles } from './commitLog'
import type { Files } from './contract'
import { FileCards } from './FileCards'
import { FilesSheet } from './FilesSheet'
import { FileTree } from './FileTree'
import { Loading, Notice } from './Notice'
import { Connect } from './SentNote'
import { SidePanel } from './SidePanel'
import { useFiles } from './useFiles'
import type { Layout } from './useLayout'

type Frame = {
  layout: Layout
  small: boolean
  phone: boolean
  url: string
  providerName: string
  commitsPart: BottomBarPart
  file?: string | null
}

export function CommitChanges({ found, onRetry, frame }: { found: CommitFiles | null; onRetry: () => void; frame: Frame }) {
  if (found?.state === 'ready') return <CommitFilesView files={found.files} frame={frame} />
  return (
    <>
      {found?.state === 'failed' ? (
        <Notice
          title="The commit’s changes can’t be shown"
          what={
            <>
              {found.problem.said} <Connect page={found.problem.connect} />
            </>
          }
          onRetry={found.problem.connect ? undefined : onRetry}
        />
      ) : (
        <Loading what="Loading the commit’s changes" />
      )}
      {frame.phone && <BottomBar files={null} comments={null} commits={frame.commitsPart} />}
    </>
  )
}

const NOTHING_SAID: null[] = []
const goNowhere = () => {}

function CommitFilesView({ files, frame }: { files: Files; frame: Frame }) {
  const { layout, small, phone, url, providerName, commitsPart, file = null } = frame
  const view = useFiles(files.files)
  const [isSheetOpen, setSheetOpen] = useState(false)
  const count = view.items.length

  const { items, pick } = view
  useEffect(() => {
    if (file !== null) pick(items.findIndex(({ path }) => path === file))
  }, [items, pick, file])

  const pickInSheet = (file: number) => {
    setSheetOpen(false)
    afterBackEntries(() => view.pick(file))
  }
  return (
    <>
      <div className="viewer-columns">
        {!phone && (
          <SidePanel panel="files" head={null}>
            <FileTree view={view} talks={NOTHING_SAID} onPick={view.pick} />
          </SidePanel>
        )}
        <div className="viewer-changes">
          <FileCards
            view={view}
            files={files}
            layout={layout}
            oneNumber={small}
            url={url}
            providerName={providerName}
            talks={null}
            writing={null}
            onPick={null}
            onGo={goNowhere}
            whenNone={<EmptyState title="No files changed" description="This commit has no changes of its own." />}
          />
        </div>
      </div>
      {phone && (
        <>
          <BottomBar files={{ count, onOpen: () => setSheetOpen(true) }} comments={null} commits={commitsPart} />
          <FilesSheet open={isSheetOpen} onClose={() => setSheetOpen(false)} title={`Files ${count}`}>
            <FileTree view={view} talks={NOTHING_SAID} onPick={pickInSheet} />
          </FilesSheet>
        </>
      )}
    </>
  )
}
