import { copyText, IconButton } from '@brxsys/ui-kit'
import { Check, ChevronDown, ChevronRight, Copy, MessageSquare } from '@brxsys/ui-kit/icons'
import { memo, useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { ChangePill } from './ChangePill'
import { elementId, whyNoLines, type Item } from './files'
import type { FileTalk, Thing } from './grouped'
import { LineCounts } from './LineCounts'
import { Lines } from './Lines'
import type { Range } from './places'
import { Things } from './Things'
import { splitPath } from './tree'
import type { Layout } from './useLayout'

type FileCardProps = {
  item: Item
  folded: boolean
  onFold: (id: string, folded: boolean) => void
  layout: Layout
  /** One column of line numbers instead of two. */
  oneNumber: boolean
  /** The merge request's own page. */
  url: string
  providerName: string
  talk: FileTalk | null
  /** The lines that are being commented on. */
  from: number | null
  to: number | null
  /** Null when the user can't comment. */
  onPick: ((id: string, range: Range, row: number, more: boolean) => void) | null
  onGo: (thing: Thing) => void
}

/** One file with its changes. There can be hundreds, so it's only drawn again when it's another. */
export const FileCard = memo(function FileCard(props: FileCardProps) {
  const { item, folded, onFold, layout, oneNumber, url, providerName, talk, from, to, onPick, onGo } = props
  const { id, path, file, lines, pairs, width } = item
  const [folder, name] = splitPath(path)
  const none = folded ? null : whyNoLines(item)
  const pick = useCallback((range: Range, row: number, more: boolean) => onPick?.(id, range, row, more), [onPick, id])
  const picked = useMemo(() => (from === null || to === null ? null : { from, to }), [from, to])
  const { under, below } = useMemo(() => layOut(talk), [talk])
  return (
    <section id={elementId(id)} className="file" aria-label={path}>
      <div className="file-head">
        <button type="button" className="file-fold" aria-expanded={!folded} title={path} onClick={() => onFold(id, !folded)}>
          {folded ? <ChevronRight aria-hidden /> : <ChevronDown aria-hidden />}
          <span className="file-path">
            <span className="file-folder">{folder}</span>
            <span className="file-name">{name}</span>
          </span>
        </button>
        <LineCounts added={file.added} removed={file.removed} />
        <ChangePill change={file.change} />
        <CopyPath path={path} />
        {talk && talk.comments > 0 && (
          <button type="button" className="file-talk" onClick={() => onGo(talk.things.find(({ discussion }) => discussion)!)}>
            <MessageSquare aria-hidden />
            {talk.comments}
            <span className="file-talk-word"> {talk.comments === 1 ? 'comment' : 'comments'}</span>
          </button>
        )}
      </div>
      {!folded && file.change === 'renamed' && (
        <p className="file-note">
          Renamed from <code>{file.old_path}</code>
        </p>
      )}
      {none && (
        <p className="file-note">
          {none.why}{' '}
          {none.elsewhere && (
            <a href={url} target="_blank" rel="noreferrer">
              Open in {providerName}
            </a>
          )}
        </p>
      )}
      {!folded && lines.length > 0 && (
        <Lines
          lines={lines}
          pairs={layout === 'split' ? pairs : null}
          width={width}
          oneNumber={oneNumber}
          under={under}
          picked={picked}
          onPick={onPick && pick}
        />
      )}
      {!folded && below && <div className="line-talk">{below}</div>}
    </section>
  )
})

/** What goes under which line, and what's below them all. */
function layOut(talk: FileTalk | null): { under: Map<number, ReactNode>; below: ReactNode } {
  const rows = new Map<number, Thing[]>()
  const below: Thing[] = []
  for (const thing of talk?.things ?? []) {
    if (thing.spot.kind !== 'lines') below.push(thing)
    else rows.set(thing.spot.to, [...(rows.get(thing.spot.to) ?? []), thing])
  }
  const under = new Map([...rows].map(([row, things]) => [row, <Things key={row} things={things} />]))
  return { under, below: below.length > 0 && <Things things={below} /> }
}

function CopyPath({ path }: { path: string }) {
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), 1500)
    return () => clearTimeout(timer)
  }, [copied])
  return (
    <IconButton
      size="sm"
      variant="ghost"
      className="file-copy"
      icon={copied ? <Check /> : <Copy />}
      label={copied ? 'Copied' : 'Copy the path'}
      onClick={async () => setCopied(await copyText(path))}
    />
  )
}
