import { Card, Container } from '@brxsys/ui-kit'
import { useEffect, useSyncExternalStore } from 'react'
import { Crumbs } from './Crumbs'
import type { OpenProject } from './openProject'
import { PROJECTS } from './pageHash'
import { nameOf } from './projects'
import { EVERY_OPEN_ONE } from './reviews'
import { system } from './session'
import { TaskLinks } from './TaskLinks'
import type { Tasks } from './tasks'
import { useReview } from './useReview'
import { ASK_AGAIN_MS, useWhileVisible } from './useWhileVisible'
import { OpenedReview } from './Viewer'

type ReviewPageProps = { project: OpenProject; tasks: Tasks; address: string; commit: string | null; onCommit: (commit: string | null) => void }

export function ReviewPage({ project: open, tasks, address, commit, onCommit }: ReviewPageProps) {
  const opened = useReview(system, address)
  const { project, list } = open.snapshot()
  const review = opened.shown.state === 'ready' ? opened.shown.review : list?.snapshot().reviews?.find(({ url }) => url === address)
  const url = review?.url ?? address
  const found = useSyncExternalStore(tasks.subscribe, tasks.snapshot)
  useEffect(() => void tasks.find([url]), [tasks, url])
  useWhileVisible(ASK_AGAIN_MS, () => tasks.find([url]))

  const toList = { kind: 'project', project: open.address, filter: list?.snapshot().filter ?? EVERY_OPEN_ONE } as const
  return (
    <Container className="open-page">
      <Card className="open-card">
        <Crumbs
          above={[
            { label: 'Projects', to: PROJECTS },
            { label: project?.name ?? nameOf(open.address), to: toList },
            { label: 'Merge requests', to: toList },
          ]}
          here={review?.number ?? 'Merge request'}
        />
        <OpenedReview opened={opened} address={address} commit={commit} onCommit={onCommit} fix="" titled beside={<TaskLinks tasks={found.get(url)} />} />
      </Card>
    </Container>
  )
}
