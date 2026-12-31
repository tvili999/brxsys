import { Button } from '@brxsys/ui-kit'

/** That something goes on, and how many bytes are written. Only `text` is read out: those change all the time. */
export function Progress({ text, written = 0 }: { text: string; written?: number }) {
  return (
    <div className="ui-progress" role="status">
      <span className="bx-spinner" aria-hidden="true" />
      <span>
        {text}
        {written > 0 && <span aria-hidden="true"> {(written / 1_000).toFixed(1)} KB written</span>}
      </span>
    </div>
  )
}

/** That the user answered the UI, so it only shows what they chose. */
export function Answered() {
  return (
    <p className="ui-answered" role="status">
      Answered
    </p>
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
