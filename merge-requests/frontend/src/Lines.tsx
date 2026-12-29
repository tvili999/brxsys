import { useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import type { Line, Pair } from './diff'
import { MAX_LINE } from './files'

/** The rows are drawn in parts of this many, and only those near the window. */
const PART = 60
/** The height of a row, as in files.css. All rows have it, so parts that aren't drawn keep their room. */
const ROW_PX = 22
/** How far outside the window a part is drawn. */
const NEAR_PX = 1500

/** The lines under each other. */
export function Lines({ lines, width, oneNumber }: { lines: Line[]; width: number; oneNumber: boolean }) {
  const numbers = oneNumber ? (line: Line) => [line.new ?? line.old] : (line: Line) => [line.old, line.new]
  return <Side lines={lines} width={width} numbers={numbers} />
}

/** The lines before and after the change side by side, each side scrolling its own long lines. */
export function SplitLines({ pairs, width }: { pairs: Pair[]; width: { left: number; right: number } }) {
  return (
    <div className="split">
      <Side lines={pairs.map((pair) => pair.left)} width={width.left} numbers={(line) => [line.old]} />
      <Side lines={pairs.map((pair) => pair.right)} width={width.right} numbers={(line) => [line.new]} right />
    </div>
  )
}

type SideProps = {
  /** Null where only the other side has a line. */
  lines: (Line | null)[]
  /** The columns of the longest line. */
  width: number
  numbers: (line: Line) => (number | null)[]
  /** The right side leaves the start of a part to the left one. */
  right?: boolean
}

function Side({ lines, width, numbers, right = false }: SideProps) {
  const parts = Array.from({ length: Math.ceil(lines.length / PART) }, (_, at) => lines.slice(at * PART, (at + 1) * PART))
  return (
    <div className="lines">
      <div className="lines-all" style={{ '--columns': width } as CSSProperties}>
        {parts.map((part, at) => (
          <Part key={at} rows={part.length}>
            {() => part.map((line, row) => <Row key={row} line={line} numbers={line ? numbers(line) : []} silent={right && line?.kind === 'hunk'} />)}
          </Part>
        ))}
      </div>
    </div>
  )
}

const SIGNS = { added: '+', removed: '-', context: '', hunk: '', note: '' }

function Row({ line, numbers, silent }: { line: Line | null; numbers: (number | null)[]; silent: boolean }) {
  if (!line) return <div className="line line--none" />
  if (line.kind === 'hunk') return <div className="line line--hunk">{silent ? '' : line.text}</div>
  const { kind, text } = line
  return (
    <div className={`line line--${kind}`}>
      <span className="line-numbers">
        {numbers.map((number, at) => (
          <span key={at}>{number}</span>
        ))}
      </span>
      <span className="line-sign">{SIGNS[kind]}</span>
      <span className="line-text">
        {text.slice(0, MAX_LINE)}
        {text.length > MAX_LINE && <span className="line-cut">… and {text.length - MAX_LINE} more characters</span>}
      </span>
    </div>
  )
}

/** Some rows, drawn only while they're near the window. */
function Part({ rows, children }: { rows: number; children: () => ReactNode }) {
  const element = useRef<HTMLDivElement>(null)
  const [near, setNear] = useState(false)
  useLayoutEffect(() => {
    const part = element.current!
    // At once for what's in sight, so that it doesn't flash.
    const { top, bottom } = part.getBoundingClientRect()
    setNear(bottom > -NEAR_PX && top < window.innerHeight + NEAR_PX)
    return watch(part, setNear)
  }, [])
  return (
    <div ref={element} className="lines-part" style={{ height: rows * ROW_PX }}>
      {near && children()}
    </div>
  )
}

const watched = new WeakMap<Element, (near: boolean) => void>()
let observer: IntersectionObserver | null = null

/** Tells when the element comes near the window and when it leaves. One observer watches them all. */
function watch(element: Element, onChange: (near: boolean) => void): () => void {
  // The document as the root: in a frame, the margin wouldn't count without it.
  observer ??= new IntersectionObserver(
    (entries) => entries.forEach((entry) => watched.get(entry.target)?.(entry.isIntersecting)),
    { root: document, rootMargin: `${NEAR_PX}px 0px` },
  )
  watched.set(element, onChange)
  observer.observe(element)
  return () => {
    watched.delete(element)
    observer?.unobserve(element)
  }
}
