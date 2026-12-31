import { useState } from 'react'
import { errorMessage, isGone } from '../api'
import { useCopying } from './useCopying'

type SetupKey = { status: 'hidden' | 'loading' } | { status: 'shown'; key: string } | { status: 'failed'; reason: string }

const HIDDEN: SetupKey = { status: 'hidden' }

export function useSetupKey(load: () => Promise<string>, onGone?: () => void) {
  const [setupKey, setSetupKey] = useState(HIDDEN)
  const { isCopied, problem, copy } = useCopying()

  const show = async () => {
    setSetupKey({ status: 'loading' })
    try {
      setSetupKey({ status: 'shown', key: await load() })
    } catch (err) {
      setSetupKey({ status: 'failed', reason: errorMessage(err) })
      if (isGone(err)) onGone?.()
    }
  }

  return {
    setupKey,
    isCopied,
    copyProblem: problem,
    copy: () => {
      if (setupKey.status === 'shown') void copy(setupKey.key)
    },
    toggle: () => {
      if (setupKey.status === 'shown') setSetupKey(HIDDEN)
      else if (setupKey.status !== 'loading') void show()
    },
  }
}
