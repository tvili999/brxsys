import { Button } from '@brxsys/ui-kit'
import { TriangleAlert } from '@brxsys/ui-kit/icons'
import type { Draft } from './drafts'
import type { Status } from './talk'
import { useDesk } from './useDesk'

/** Under a comment that isn't surely sent: what's happening with it, and what can be done. */
export function SentNote({ draft, status, onEdit }: { draft: Draft; status: Status; onEdit: () => void }) {
  const { talk, service } = useDesk()
  if (status.kind === 'sending' || status.kind === 'looking') {
    return (
      <p className="sent-note" role="status">
        <span className="bx-spinner" aria-hidden />
        {status.kind === 'sending' ? 'Sending…' : `${service} didn’t answer yet. Looking whether it arrived…`}
      </p>
    )
  }
  const said =
    status.kind === 'missing'
      ? `${service} didn’t answer, and this isn’t there.`
      : status.kind === 'unclear'
        ? `It isn’t known whether this arrived. ${status.said}`
        : status.said
  return (
    <div className="sent-note sent-note--failed" role="alert">
      <TriangleAlert aria-hidden />
      <span className="sent-note-said">{said}</span>
      <span className="sent-note-actions">
        {status.kind === 'unclear' ? (
          <Button size="sm" onClick={() => void talk.lookAgain(draft.id)}>
            Look again
          </Button>
        ) : (
          <>
            <Button size="sm" variant="primary" onClick={() => void talk.send(draft.id)}>
              Send again
            </Button>
            <Button size="sm" onClick={onEdit}>
              Edit
            </Button>
          </>
        )}
        {status.kind !== 'missing' && <Connect page={status.connect} />}
      </span>
    </div>
  )
}

/** Leads to the page to connect an account, when that's what is missing. */
export function Connect({ page }: { page: string | null }) {
  const { connect } = useDesk()
  if (!page) return null
  return (
    <Button size="sm" onClick={() => connect(page)}>
      Connect your account
    </Button>
  )
}
