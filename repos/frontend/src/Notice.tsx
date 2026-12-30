import { Button, EmptyState } from '@brxsys/ui-kit'
import { RefreshCw, TriangleAlert } from '@brxsys/ui-kit/icons'
import type { ReactNode } from 'react'
import { shortAddress, type Problem } from './open'

/** What's in the viewer's place while there's nothing to show. */
export function Notice({ title, what, icon, onRetry }: { title: string; what: ReactNode; icon?: ReactNode; onRetry?: () => void }) {
  return (
    <EmptyState
      className="notice"
      role="alert"
      icon={icon ?? <TriangleAlert />}
      title={title}
      description={what}
      action={
        onRetry && (
          <Button size="sm" icon={<RefreshCw />} onClick={onRetry}>
            Try again
          </Button>
        )
      }
    />
  )
}

export function Loading({ what = 'Loading the merge request' }: { what?: string }) {
  return (
    <div className="loading">
      <span className="bx-spinner" role="status" aria-label={what} />
    </div>
  )
}

/** Why the merge request isn't shown, and what to do about it. */
export function ProblemNotice({ problem, address, inTask, onRetry }: { problem: Problem; address: string; inTask: boolean; onRetry: () => void }) {
  const fix = inTask ? 'Correct “mr” in the task’s metadata.' : 'Correct it above.'
  switch (problem.kind) {
    case 'signed-out':
      return <Notice title="Nobody is signed in" what="Open this page in brxsys, where you’re signed in." />
    case 'not-an-address':
      return (
        <Notice
          title="This isn’t an address"
          what={
            <>
              “{shortAddress(address)}” should be the whole address of a merge request, such as
              https://gitlab.example.com/group/project/-/merge_requests/41. {fix}
            </>
          }
        />
      )
    case 'no-provider': {
      const silent = problem.silent.join(', ')
      return (
        <Notice
          title={`No provider for ${problem.host}`}
          what={
            silent
              ? `These providers didn’t say which addresses they’re for: ${silent}. See whether they’re running.`
              : `Merge requests come from provider packages. Install one for ${problem.host}, or add the address in the settings of one you have.`
          }
          onRetry={onRetry}
        />
      )
    }
    case 'not-a-review':
      return <Notice title="This isn’t a merge request" what={`${problem.said} ${fix}`} />
    case 'missing':
      return (
        <Notice
          title="This merge request can’t be found"
          what={`${problem.said} See whether the address is right, and whether your account there can see it.`}
          onRetry={onRetry}
        />
      )
    case 'unreachable':
      return <Notice title="The provider can’t be reached" what={`${problem.said} Try again in a moment.`} onRetry={onRetry} />
    case 'refused':
      return <Notice title="The merge request didn’t open" what={problem.said} onRetry={onRetry} />
  }
}
