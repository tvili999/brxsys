import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import type { Review } from './contract'
import type { At } from './discussions'
import { rememberPlace } from './keepPlace'
import { Merger } from './merger'
import { askAgainAfter } from './merging'
import { ASK_AGAIN_MS, useWhileVisible } from './useWhileVisible'

type Asked = {
  at: At
  review: Review
  knowsOfNewer: boolean
  lookAgain: () => void
  showNewer: () => void
}

export function useMerging({ at, review, knowsOfNewer, lookAgain, showNewer }: Asked) {
  const has = at.provider.merging
  const { version, state } = review
  const merger = useMemo(() => new Merger(at), [at])
  const subscribe = useCallback(
    (listener: () => void) =>
      merger.subscribe(() => {
        rememberPlace()
        listener()
      }),
    [merger],
  )
  const { known, problem, step } = useSyncExternalStore(subscribe, merger.snapshot)
  const [isAsking, setAsking] = useState(false)

  useEffect(() => {
    if (!has) return
    merger.start()
    return () => merger.stop()
  }, [merger, has, version])
  useWhileVisible(askAgainAfter(known, ASK_AGAIN_MS), () => (has && known?.state !== 'merged' ? merger.refresh() : null))

  const isStray = known !== null && step?.kind !== 'rebasing' && !knowsOfNewer && (known.version !== version || known.state !== state)
  useEffect(() => {
    if (isStray) lookAgain()
  }, [isStray, known, lookAgain])

  const isMerged = state === 'merged' || known?.state === 'merged'
  return {
    merger,
    known: has ? known : null,
    problem: has && !known ? problem : null,
    step,
    isMerged,
    hasNewer: knowsOfNewer || step?.kind === 'outdated' || (known !== null && known.version !== version),
    isAsking: isAsking && !isMerged,
    ask() {
      merger.forget()
      setAsking(true)
      void merger.refresh()
    },
    close() {
      setAsking(false)
      merger.forget()
    },
    showNewer() {
      setAsking(false)
      showNewer()
    },
    rebase: () => void merger.rebase(version, showNewer),
  }
}

export type MergingView = ReturnType<typeof useMerging>
