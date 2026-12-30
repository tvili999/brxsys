import { useEffect, useRef, useState } from 'react'
import { copyValue } from '../clipboard'

const COPIED_FOR_MS = 1_500

export function useCopying() {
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
