import { Banner, Button } from '@brxsys/ui-kit'
import { KeyRound, RefreshCw } from '@brxsys/ui-kit/icons'
import { useEffect, useRef } from 'react'
import { watch } from './near'
import { Notice } from './Notice'
import type { Trouble } from './open'

const saidBy = (trouble: Trouble) => ('said' in trouble ? trouble.said : '')

export function NothingLoaded({ what, trouble, name, onRetry }: { what: string; trouble: Trouble; name: string; onRetry: () => void }) {
  const said = saidBy(trouble)
  if (trouble.kind === 'missing') return <Notice title="This project can’t be found" what={`${said} See whether the address is right.`} onRetry={onRetry} />
  if (trouble.kind === 'unreachable') return <Notice title={`${name} can’t be reached`} what={`${said} It’s asked again every 30 seconds.`} onRetry={onRetry} />
  return <Notice title={`The ${what} didn’t load`} what={said} onRetry={onRetry} />
}

type OutOfDateProps = { what: string; trouble: Trouble; isAsking: boolean; onRetry: () => void; onConnect: () => void }

export function OutOfDate({ what, trouble, isAsking, onRetry, onConnect }: OutOfDateProps) {
  if (trouble.kind === 'connect') {
    return (
      <Banner
        tone="peach"
        icon={<KeyRound />}
        title="Connect your account again"
        actions={
          <Button size="sm" onClick={onConnect}>
            Connect
          </Button>
        }
      >
        The {what} can’t be brought up to date without it.
      </Banner>
    )
  }
  return (
    <Banner
      title={`The ${what} can’t be brought up to date`}
      actions={
        <Button size="sm" loading={isAsking} onClick={onRetry}>
          Try again
        </Button>
      }
    >
      {trouble.said}
    </Banner>
  )
}

type MorePagesProps = { next: string | null; isBusy: boolean; trouble: Trouble | null; onMore: () => void }

export function MorePages({ next, isBusy, trouble, onMore }: MorePagesProps) {
  const end = useRef<HTMLDivElement>(null)
  const latest = useRef(onMore)
  useEffect(() => {
    latest.current = onMore
  })
  const isReady = next !== null && !isBusy && !trouble
  useEffect(() => {
    if (!isReady) return
    return watch(end.current!, (isNear) => {
      if (isNear) latest.current()
    })
  }, [isReady, next])
  if (next === null) return null
  return (
    <div ref={end} className="reviews-more">
      {trouble ? (
        <>
          <span role="alert">{saidBy(trouble) || 'The next ones didn’t load.'}</span>
          <Button size="sm" icon={<RefreshCw />} onClick={onMore}>
            Try again
          </Button>
        </>
      ) : (
        <span className="bx-spinner" role="status" aria-label="Loading more" />
      )}
    </div>
  )
}
