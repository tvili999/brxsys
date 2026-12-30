import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { isGone, type IssuedCode } from '../api'
import { followCode, type CodeFeed, type CodeState } from './codeFeed'
import { useCopying } from './useCopying'

export function useOneTimeCode(load: () => Promise<IssuedCode>, onGone?: () => void) {
  const [state, setState] = useState<CodeState>({ status: 'loading' })
  const feed = useRef<CodeFeed>(null)
  const { isCopied, problem, copy } = useCopying()

  const onState = useEffectEvent((state: CodeState) => {
    setState(state)
    if (state.status === 'failed' && isGone(state.error)) onGone?.()
  })

  useEffect(() => {
    const following = followCode(load, onState)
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
  }, [load])

  return {
    state,
    isCopied,
    copyProblem: problem,
    retry: () => feed.current?.retry(),
    copy: () => {
      if (state.status === 'current') void copy(state.code)
    },
  }
}
