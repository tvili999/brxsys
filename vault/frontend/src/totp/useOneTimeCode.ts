import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { errorMessage, isGone, type IssuedCode } from '../api'
import { copyValue } from '../clipboard'
import { followCode, type CodeFeed, type CodeState } from './codeFeed'

export type CodeSource = { code: () => Promise<IssuedCode>; setupKey: () => Promise<string> }

type SetupKey = { status: 'hidden' | 'loading' } | { status: 'shown'; key: string } | { status: 'failed'; reason: string }

const COPIED_FOR_MS = 1_500
const HIDDEN: SetupKey = { status: 'hidden' }

export function useOneTimeCode(source: CodeSource, onGone?: () => void) {
  const [state, setState] = useState<CodeState>({ status: 'loading' })
  const [setupKey, setSetupKey] = useState(HIDDEN)
  const feed = useRef<CodeFeed>(null)
  const code = useCopying()
  const key = useCopying()

  const onState = useEffectEvent((state: CodeState) => {
    setState(state)
    if (state.status === 'failed' && isGone(state.error)) onGone?.()
  })

  useEffect(() => {
    const following = followCode(source.code, onState)
    const followWhileVisible = () => {
      if (document.visibilityState === 'hidden') following.pause()
      else following.resume()
    }
    feed.current = following
    followWhileVisible()
    document.addEventListener('visibilitychange', followWhileVisible)
    return () => {
      document.removeEventListener('visibilitychange', followWhileVisible)
      following.pause()
    }
  }, [source])

  const showSetupKey = async () => {
    setSetupKey({ status: 'loading' })
    try {
      setSetupKey({ status: 'shown', key: await source.setupKey() })
    } catch (err) {
      setSetupKey({ status: 'failed', reason: errorMessage(err) })
      if (isGone(err)) onGone?.()
    }
  }

  return {
    state,
    setupKey,
    isCodeCopied: code.isCopied,
    isKeyCopied: key.isCopied,
    copyProblem: code.problem ?? key.problem,
    retry: () => feed.current?.retry(),
    copyCode: () => {
      if (state.status === 'current') void code.copy(state.code)
    },
    copySetupKey: () => {
      if (setupKey.status === 'shown') void key.copy(setupKey.key)
    },
    toggleSetupKey: () => {
      if (setupKey.status === 'shown') setSetupKey(HIDDEN)
      else if (setupKey.status !== 'loading') void showSetupKey()
    },
  }
}

function useCopying() {
  const [isCopied, setIsCopied] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const timer = useRef<number>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])

  const copy = async (text: string) => {
    window.clearTimeout(timer.current)
    const isDone = await copyValue(text)
    setIsCopied(isDone)
    setProblem(isDone ? null : 'Couldn’t copy it: the browser didn’t allow it')
    if (isDone) timer.current = window.setTimeout(() => setIsCopied(false), COPIED_FOR_MS)
  }

  return { isCopied, problem, copy }
}
