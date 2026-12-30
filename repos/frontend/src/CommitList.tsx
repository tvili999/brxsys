import { Check, GitCommitHorizontal, GitPullRequest } from '@brxsys/ui-kit/icons'
import { memo, useCallback, useEffect, useRef, type KeyboardEvent, type ReactNode } from 'react'
import { shortId, type Commit } from './commits'
import { LineCounts } from './LineCounts'
import { splitMessage } from './message'

type CommitListProps = { oldestFirst: Commit[]; picked: string | null; onPick: (commit: string | null) => void }

export function CommitList({ oldestFirst, picked, onPick }: CommitListProps) {
  const list = useRef<HTMLUListElement>(null)
  const pick = useLatest(onPick)

  useEffect(() => {
    const frame = requestAnimationFrame(() => focusRow(list.current?.querySelector<HTMLElement>('[aria-current]')))
    return () => cancelAnimationFrame(frame)
  }, [])

  return (
    <ul ref={list} className="commit-list" onKeyDown={moveBetweenRows}>
      <li className="commit-list-all">
        <Row id={null} current={picked === null} icon={<GitPullRequest aria-hidden />} title="All changes" onPick={pick} />
      </li>
      {oldestFirst.toReversed().map((commit) => (
        <li key={commit.id}>
          <CommitRow commit={commit} current={commit.id === picked} onPick={pick} />
        </li>
      ))}
    </ul>
  )
}

type Pick = (commit: string | null) => void

const CommitRow = memo(function CommitRow({ commit, current, onPick }: { commit: Commit; current: boolean; onPick: Pick }) {
  const { title } = splitMessage(commit.message)
  return (
    <Row id={commit.id} current={current} icon={<GitCommitHorizontal aria-hidden />} title={title ?? 'No commit message'} onPick={onPick}>
      <span className="commit-row-by">
        <code>{shortId(commit.id)}</code>
        <span aria-hidden>·</span>
        <span className="commit-row-author">{commit.author || 'Someone'}</span>
      </span>
      <LineCounts added={commit.added} removed={commit.removed} />
    </Row>
  )
})

type RowProps = { id: string | null; current: boolean; icon: ReactNode; title: string; onPick: Pick; children?: ReactNode }

function Row({ id, current, icon, title, onPick, children }: RowProps) {
  return (
    <button type="button" className="commit-row" aria-current={current || undefined} title={title} onClick={() => onPick(id)}>
      {icon}
      <span className="commit-row-title">{title}</span>
      {children}
      {current && <Check className="commit-row-check" aria-hidden />}
    </button>
  )
}

function useLatest(onPick: Pick): Pick {
  const latest = useRef(onPick)
  useEffect(() => {
    latest.current = onPick
  })
  return useCallback((commit) => latest.current(commit), [])
}

function focusRow(row: HTMLElement | null | undefined) {
  const scroller = row?.closest<HTMLElement>('.commit-popover, .bx-modal-body')
  if (!row || !scroller) return
  row.focus({ preventScroll: true })
  const { top, bottom } = row.getBoundingClientRect()
  const inside = scroller.getBoundingClientRect()
  if (top < inside.top) scroller.scrollTop -= inside.top - top + row.offsetHeight
  else if (bottom > inside.bottom) scroller.scrollTop += bottom - inside.bottom + row.offsetHeight
}

function moveBetweenRows(event: KeyboardEvent<HTMLUListElement>) {
  const rows = [...event.currentTarget.querySelectorAll<HTMLElement>('.commit-row')]
  const at = rows.indexOf(document.activeElement as HTMLElement)
  const targets: Record<string, number> = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }
  const target = targets[event.key]
  if (target === undefined) return
  event.preventDefault()
  focusRow(rows[target])
}
