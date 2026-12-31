import { afterBackEntries, Avatar, Button, IconButton, Modal } from '@brxsys/ui-kit'
import { ChevronDown, ChevronRight, GitPullRequest, X } from '@brxsys/ui-kit/icons'
import { useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { CutWhenLong, WrittenAt } from './CommitCard'
import { shortId } from './commits'
import { countLines, prepareFiles } from './files'
import type { Files } from './contract'
import { Rows } from './FileTree'
import { Chip, type Reviews } from './GraphRow'
import type { ProjectCommit } from './history'
import type { Row } from './lanes'
import { LineCounts } from './LineCounts'
import { Markdown } from './Markdown'
import { asMarkdown, splitMessage } from './message'
import { goTo, type Place } from './pageHash'
import { PlaceLink } from './PlaceLink'
import type { ProjectCommits } from './projectCommits'
import { useTree } from './useTree'

type Where = { project: string; commits: ProjectCommits; reviews: Reviews }

const NOTHING_SAID: null[] = []
const TITLE_FITS = 72

const changesOf = (project: string, { id }: ProjectCommit, file: string | null = null): Place => ({ kind: 'commit', project, commit: id, file })

export function GraphCommit({ row, small, project, commits, reviews }: Where & { row: Row; small: boolean }) {
  const { commit, refs } = row
  const { title, body } = useMemo(() => splitMessage(commit.message), [commit])
  const author = commit.author || 'Someone'
  const isTitleCut = title !== null && title.length > TITLE_FITS
  return (
    <article className="graph-commit" aria-label="The commit">
      <div className="commit-by graph-commit-by">
        <Avatar name={author} size={24} shape="circle" aria-hidden />
        <strong className="commit-author">{author}</strong>
        <WrittenAt at={commit.created_at} />
        <code className="graph-commit-hash" title={commit.id}>
          {shortId(commit.id)}
        </code>
      </div>
      <PlaceLink className="bx-button bx-button--sm bx-button--soft graph-commit-open" to={changesOf(project, commit)}>
        <GitPullRequest aria-hidden />
        Open changes
      </PlaceLink>
      <div className="graph-commit-message">
        {refs.length > 2 && <AllRefs row={row} project={project} reviews={reviews} />}
        {isTitleCut && <h3 className="graph-commit-title">{title}</h3>}
        {body ? <Body commit={commit} body={body} /> : !isTitleCut && <p className="graph-commit-none">The title is all it says.</p>}
      </div>
      <CommitFiles key={commit.id} commit={commit} commits={commits} startsFolded={small} onPick={(file) => goTo(changesOf(project, commit, file))} />
    </article>
  )
}

export function GraphCommitSheet({ row, project, commits, reviews, onClose }: Where & { row: Row | null; onClose: () => void }) {
  const commit = row?.commit
  const { title, body } = useMemo(() => splitMessage(commit?.message ?? ''), [commit])
  const author = commit?.author || 'Someone'
  const open = (file: string | null) => {
    if (!commit) return
    onClose()
    afterBackEntries(() => goTo(changesOf(project, commit, file)))
  }
  return (
    <Modal
      open={row !== null}
      onClose={onClose}
      className="files-sheet graph-sheet"
      title={
        commit && (
          <span className="graph-sheet-by">
            <Avatar name={author} size={24} shape="circle" aria-hidden />
            <strong className="commit-author">{author}</strong>
            <WrittenAt at={commit.created_at} />
            <code>{shortId(commit.id)}</code>
            <IconButton variant="ghost" icon={<X />} label="Close" onClick={onClose} />
          </span>
        )
      }
      actions={
        <Button variant="primary" block icon={<GitPullRequest />} onClick={() => open(null)}>
          Open changes
        </Button>
      }
    >
      {row && commit && (
        <>
          <h3 className="graph-commit-title">{title ?? 'No commit message'}</h3>
          {row.refs.length > 1 && <AllRefs row={row} project={project} reviews={reviews} />}
          {body && (
            <div className="graph-sheet-message">
              <Body commit={commit} body={body} />
            </div>
          )}
          <CommitFiles key={commit.id} commit={commit} commits={commits} startsFolded={false} onPick={open} />
        </>
      )}
    </Modal>
  )
}

const Body = ({ commit, body }: { commit: ProjectCommit; body: string }) => (
  <CutWhenLong>
    <Markdown text={asMarkdown(body)} base={commit.url} />
  </CutWhenLong>
)

const AllRefs = ({ row: { refs, color }, project, reviews }: Omit<Where, 'commits'> & { row: Row }) => (
  <div className={`graph-commit-refs graph-color--${color}`}>
    {refs.map((ref) => (
      <Chip key={`${ref.kind} ${ref.name}`} of={ref} reviews={reviews} project={project} />
    ))}
  </div>
)

type CommitFilesProps = { commit: ProjectCommit; commits: ProjectCommits; startsFolded: boolean; onPick: (path: string) => void }

function CommitFiles({ commit: { id }, commits, startsFolded, onPick }: CommitFilesProps) {
  const found = useSyncExternalStore(commits.subscribe, commits.snapshot).files.get(id)
  useEffect(() => void commits.openFiles(id), [commits, id])
  if (found?.state === 'ready') return <ReadyFiles files={found.files} startsFolded={startsFolded} onPick={onPick} />
  return (
    <div className="graph-files">
      {found?.state === 'failed' ? (
        <p className="graph-files-none" role="alert">
          {found.problem.said}{' '}
          <Button size="sm" onClick={() => void commits.openFiles(id)}>
            Try again
          </Button>
        </p>
      ) : (
        <span className="bx-spinner" role="status" aria-label="Loading the files" />
      )}
    </div>
  )
}

function ReadyFiles({ files: { files, incomplete }, startsFolded, onPick }: { files: Files; startsFolded: boolean; onPick: (path: string) => void }) {
  const { items, tree: whole } = useMemo(() => prepareFiles(files), [files])
  const tree = useTree(items, whole)
  const [isOpen, setOpen] = useState(!startsFolded)
  const Chevron = isOpen ? ChevronDown : ChevronRight
  const head = (
    <>
      <strong>
        {items.length}
        {incomplete ? '+' : ''} {items.length === 1 ? 'file' : 'files'}
      </strong>
      <LineCounts {...countLines(files)} />
    </>
  )
  return (
    <div className="graph-files">
      {startsFolded && items.length > 0 ? (
        <button type="button" className="graph-files-head graph-files-fold" aria-expanded={isOpen} onClick={() => setOpen(!isOpen)}>
          <Chevron aria-hidden />
          {head}
        </button>
      ) : (
        <div className="graph-files-head">{head}</div>
      )}
      {isOpen && items.length > 0 && (
        <div className="tree-rows graph-files-tree">
          <Rows nodes={tree.nodes} depth={0} items={items} talks={NOTHING_SAID} reading={-1} tree={tree} onPick={(at) => onPick(items[at].path)} />
        </div>
      )}
    </div>
  )
}
