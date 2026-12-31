import type { TaskView } from '@brxsys/client'
import { useEffect, useState } from 'react'
import { Loading, Notice } from './Notice'
import { Viewer } from './Viewer'

/** The tab of a task: the merge request whose address is the task's `mr`, as it changes. */
export function TaskPage({ view }: { view: TaskView }) {
  const [address, setAddress] = useState<string | null>(null)
  const [failed, setFailed] = useState(false)
  const [attempt, setAttempt] = useState(0)

  useEffect(() => {
    view.context().then(
      ({ metadata }) => setAddress(metadata.mr ?? ''),
      () => setFailed(true),
    )
    return view.onChange(({ metadata }) => setAddress(metadata.mr ?? ''))
  }, [view, attempt])

  const retry = () => {
    setFailed(false)
    setAttempt((count) => count + 1)
  }
  if (address !== null) return <TaskReview key={address} address={address} />
  if (failed) return <Notice title="The task doesn’t answer" what="Its merge request isn’t known without it." onRetry={retry} />
  return <Loading />
}

function TaskReview({ address }: { address: string }) {
  const [commit, setCommit] = useState<string | null>(null)
  return <Viewer address={address} commit={commit} onCommit={setCommit} fix="Correct “mr” in the task’s metadata." titled={false} />
}
