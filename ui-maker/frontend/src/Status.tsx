import { Button } from '@brxsys/ui-kit'

/** That something goes on, and how far it is. Only `text` is read out: `detail` changes all the time. */
export function Progress({ text, detail }: { text: string; detail?: string }) {
  return (
    <div className="ui-progress" role="status">
      <span className="bx-spinner" aria-hidden="true" />
      <span>
        {text}
        {detail && <span aria-hidden="true"> {detail}</span>}
      </span>
    </div>
  )
}

/** What went wrong, and a way to try again if there's one. */
export function Failure({ message, onRetry }: { message: string; onRetry?: () => void }) {
  return (
    <div className="ui-failure">
      <p role="alert">{message}</p>
      {onRetry && (
        <Button size="sm" onClick={onRetry}>
          Try again
        </Button>
      )}
    </div>
  )
}
