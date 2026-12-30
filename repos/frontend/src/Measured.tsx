import { useLayoutEffect, useRef, type ReactNode } from 'react'
import { flushSync } from 'react-dom'

export function Measured({ onHeight, children }: { onHeight: (px: number) => void; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const element = box.current!
    const measure = () => onHeight(Math.round(element.getBoundingClientRect().height))
    measure()
    const observer = new ResizeObserver(() => flushSync(measure))
    observer.observe(element)
    return () => observer.disconnect()
  }, [onHeight])
  return <div ref={box}>{children}</div>
}
