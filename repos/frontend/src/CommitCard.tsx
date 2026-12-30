import { Avatar, LinkButton } from '@brxsys/ui-kit'
import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { shortId, writtenAt, type Commit } from './commits'
import { CopyButton } from './CopyButton'
import { Markdown } from './Markdown'
import { asMarkdown, splitMessage } from './message'

export function CommitCard({ commit, base }: { commit: Commit; base: string }) {
  const { title, body } = useMemo(() => splitMessage(commit.message), [commit])
  const author = commit.author || 'Someone'
  return (
    <article className="commit-card" aria-label="The commit">
      <h3 className={title ? 'commit-title' : 'commit-title commit-title--none'}>{title ?? 'No commit message'}</h3>
      <div className="commit-by">
        <Avatar name={author} size={24} shape="circle" aria-hidden />
        <strong className="commit-author">{author}</strong>
        <WrittenAt at={commit.created_at} />
        <span className="commit-id">
          <code title={commit.id}>{shortId(commit.id)}</code>
          <CopyButton text={commit.id} label="Copy the whole hash" />
        </span>
      </div>
      {body && (
        <CutWhenLong>
          <Markdown text={asMarkdown(body)} base={base} />
        </CutWhenLong>
      )}
    </article>
  )
}

export function WrittenAt({ at }: { at: string }) {
  const text = writtenAt(at)
  if (!text) return null
  return (
    <time className="commit-when" dateTime={at} title={new Date(at).toLocaleString()}>
      {text}
    </time>
  )
}

export function CutWhenLong({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  const [isLong, setLong] = useState(false)
  const [isWhole, setWhole] = useState(false)

  useLayoutEffect(() => {
    const element = box.current!
    const measure = () => {
      const limit = parseFloat(getComputedStyle(element).getPropertyValue('--cut-above'))
      setLong(element.scrollHeight > limit)
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    observer.observe(element.firstElementChild!)
    return () => observer.disconnect()
  }, [])

  const isCut = isLong && !isWhole
  return (
    <>
      <div ref={box} className={isCut ? 'commit-body commit-body--cut' : 'commit-body'} onFocus={() => setWhole(true)}>
        {children}
      </div>
      {isLong && (
        <LinkButton className="commit-more" aria-expanded={isWhole} onClick={() => setWhole(!isWhole)}>
          {isWhole ? 'Show less' : 'Show all'}
        </LinkButton>
      )}
    </>
  )
}
