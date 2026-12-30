import { Card, Container } from '@brxsys/ui-kit'
import { useEffect, useSyncExternalStore } from 'react'
import { CommitCard } from './CommitCard'
import { CommitChanges } from './CommitChanges'
import { shortId } from './commits'
import { ConnectFrame } from './ConnectFrame'
import { Crumbs } from './Crumbs'
import { HostLink } from './HostLink'
import { Loading, Notice, ProblemNotice } from './Notice'
import type { Known } from './open'
import type { OpenProject } from './openProject'
import { PROJECTS, type CommitPlace, type Place } from './pageHash'
import type { ProjectCommits } from './projectCommits'
import { nameOf } from './projects'
import { EVERY_OPEN_ONE } from './reviews'
import { FilesCount } from './Summary'
import { Switch } from './Switch'
import { useLayout } from './useLayout'

export function CommitPage({ open, place }: { open: OpenProject; place: CommitPlace }) {
  const { provider, problem, project, list, commits } = useSyncExternalStore(open.subscribe, open.snapshot)
  useEffect(() => open.open(), [open])
  const toProject: Place = { kind: 'project', project: open.address, filter: list?.snapshot().filter ?? EVERY_OPEN_ONE }
  return (
    <Container className="open-page">
      <Card className="open-card">
        <Crumbs
          above={[
            { label: 'Projects', to: PROJECTS },
            { label: project?.name ?? nameOf(open.address), to: toProject },
          ]}
          here={shortId(place.commit)}
        />
        {!provider && !problem && <Loading what="Looking for the project’s git host" />}
        {problem && <ProblemNotice problem={problem} address={open.address} fix="" onRetry={() => open.retry()} />}
        {provider && !commits && <Notice title="No commits here" what={`${provider.name || provider.pkg} can’t give a project’s commits.`} />}
        {provider && commits && <OpenedCommit commits={commits} provider={provider} id={place.commit} file={place.file} />}
      </Card>
    </Container>
  )
}

type OpenedCommitProps = { commits: ProjectCommits; provider: Known; id: string; file: string | null }

function OpenedCommit({ commits, provider, id, file }: OpenedCommitProps) {
  const state = useSyncExternalStore(commits.subscribe, commits.snapshot)
  const { layout, small, phone, choose } = useLayout()
  useEffect(() => void commits.open(id), [commits, id])
  const found = state.commits.get(id)
  const files = state.files.get(id) ?? null
  const providerName = provider.name || provider.pkg

  const failed = [found, files].find((one) => one?.state === 'failed')
  const page = failed?.state === 'failed' ? failed.problem.connect : null
  if (page) return <ConnectFrame pkg={provider.pkg} name={providerName} page={page} onConnected={() => void commits.open(id)} />
  if (found?.state === 'failed') return <Notice title="The commit can’t be shown" what={found.problem.said} onRetry={() => void commits.open(id)} />
  if (found?.state !== 'ready') return <Loading what="Loading the commit" />

  const { commit } = found
  const isMerge = commit.parents.length > 1
  return (
    <div className="viewer">
      <div className="summary">
        <div className="summary-line">
          {files?.state === 'ready' && <FilesCount files={files.files} />}
          <HostLink href={commit.url} name={providerName} />
          {!small && (
            <Switch
              label="How the changes are laid out"
              value={layout}
              options={[
                { value: 'unified', label: 'Unified' },
                { value: 'split', label: 'Split' },
              ]}
              onChange={choose}
            />
          )}
        </div>
      </div>
      <div className="commit-top">
        <CommitCard commit={commit} base={commit.url} />
      </div>
      {isMerge && <p className="commit-note">What this merge brought in: it’s compared with its first parent, {shortId(commit.parents[0])}.</p>}
      <CommitChanges
        found={files}
        onRetry={() => void commits.openFiles(id)}
        frame={{ layout, small, phone, url: commit.url, providerName, commitsPart: null, file }}
      />
    </div>
  )
}
