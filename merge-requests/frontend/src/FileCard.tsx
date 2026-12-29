import { copyText, IconButton } from '@brxsys/ui-kit'
import { Check, ChevronDown, ChevronRight, Copy } from '@brxsys/ui-kit/icons'
import { memo, useEffect, useState } from 'react'
import { ChangePill } from './ChangePill'
import { elementId, whyNoLines, type Item } from './files'
import { LineCounts } from './LineCounts'
import { Lines } from './Lines'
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
}

const NOTHING = new Map<number, never>()

/** One file with its changes. There can be hundreds, so it's only drawn again when it's another. */
export const FileCard = memo(function FileCard({ item, folded, onFold, layout, oneNumber, url, providerName }: FileCardProps) {
  const { id, path, file, lines, pairs, width } = item
  const [folder, name] = splitPath(path)
  const none = folded ? null : whyNoLines(item)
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
        <Lines lines={lines} pairs={layout === 'split' ? pairs : null} width={width} oneNumber={oneNumber} under={NOTHING} picked={null} onPick={null} />
      )}
    </section>
  )
})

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
