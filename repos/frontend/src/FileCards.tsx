import type { ReactNode } from 'react'
import type { Files } from './contract'
import { FileCard } from './FileCard'
import type { FileTalk, Thing } from './grouped'
import type { Range, Spot } from './places'
import type { FilesView } from './useFiles'
import type { Layout } from './useLayout'

type FileCardsProps = {
  view: FilesView
  files: Files
  layout: Layout
  oneNumber: boolean
  url: string
  providerName: string
  talks: (FileTalk | null)[] | null
  writing: Spot | null
  onPick: ((id: string, range: Range, row: number, more: boolean) => void) | null
  onGo: (thing: Thing) => void
  whenNone: ReactNode
}

export function FileCards({ view, files, layout, oneNumber, url, providerName, talks, writing, onPick, onGo, whenNone }: FileCardsProps) {
  const { items, folds, list, setFolded } = view
  return (
    <>
      {items.length === 0 && whenNone}
      <div ref={list} className="file-list">
        {items.map((item, at) => {
          const spot = writing?.kind === 'lines' && writing.file === at ? writing : null
          return (
            <FileCard
              key={item.id}
              item={item}
              folded={folds.get(item.id) ?? item.startsFolded}
              onFold={setFolded}
              layout={layout}
              oneNumber={oneNumber}
              url={url}
              providerName={providerName}
              talk={talks?.[at] ?? null}
              from={spot && spot.from}
              to={spot && spot.to}
              onPick={onPick}
              onGo={onGo}
            />
          )
        })}
      </div>
      {files.incomplete && (
        <p className="viewer-more">
          There are more files than can be shown here.{' '}
          <a href={url} target="_blank" rel="noreferrer">
            Open in {providerName}
          </a>
        </p>
      )}
    </>
  )
}
