import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type ReactNode, type UIEvent } from 'react'
import type { Line, Pair } from './diff'
import { MAX_LINE } from './files'
import { NEAR_PX, watch } from './near'
import { between, endOf, type Range } from './places'

/** The rows are drawn in parts of this many, and only those near the window. */
const PART = 60
/** The height of a row, as in files.css. All rows have it, so parts that aren't drawn keep their room. */
export const ROW_PX = 22

type LinesProps = {
  lines: Line[]
  /** The rows side by side. Null for the lines under each other. */
  pairs: Pair[] | null
  /** The columns of its longest line, on both sides and on each. */
  width: { all: number; left: number; right: number }
  /** One column of line numbers instead of two. */
  oneNumber: boolean
  /** What's between the lines, by the line it's under. */
  under: ReadonlyMap<number, ReactNode>
  picked: Range | null
  /** Picks lines to comment on, or with `more` those up to `row` too. Null when that can't be done. */
  onPick: ((range: Range, row: number, more: boolean) => void) | null
}

/** A row's line with its number in the file's lines, or null where only the other side has one. */
type Shown = { line: Line; row: number } | null

/** The lines of a file with what's said about them in between. */
export const Lines = memo(function Lines({ lines, pairs, width, oneNumber, under, picked, onPick }: LinesProps) {
  const sides = useMemo(() => sidesOf(lines, pairs), [lines, pairs])
  const { range, tabStop, handlers } = usePicking(lines, onPick)
  const scrolled = useRef<Record<string, number>>({ left: 0, right: 0 })

  // A long line is scrolled in all the pieces of its side.
  const onScroll = (event: UIEvent<HTMLDivElement>) => {
    const { scrollLeft, dataset } = event.currentTarget
    if (scrolled.current[dataset.side!] === scrollLeft) return
    scrolled.current[dataset.side!] = scrollLeft
    const pieces = event.currentTarget.closest('.changes')!.querySelectorAll<HTMLElement>(`.lines[data-side='${dataset.side}']`)
    for (const piece of pieces) if (piece !== event.currentTarget) piece.scrollLeft = scrollLeft
  }

  const count = sides[0].length
  const shownAt = pairs ? new Map(sides.flatMap((side) => side.flatMap((shown, at) => (shown ? [[shown.row, at] as const] : [])))) : null
  const talks = new Map<number, ReactNode[]>()
  for (const [row, talk] of [...under].sort(([a], [b]) => a - b)) {
    const at = shownAt ? (shownAt.get(row) ?? row) : row
    talks.set(at, [...(talks.get(at) ?? []), talk])
  }
  const numbers = (side: number) => (line: Line) => {
    if (pairs) return [side === 0 ? line.old : line.new]
    return oneNumber ? [line.new ?? line.old] : [line.old, line.new]
  }
  const pieces: ReactNode[] = []
  let from = 0
  const piece = (to: number) => {
    if (to <= from) return
    const start = from
    pieces.push(
      <div key={`lines ${start}`} className={pairs ? 'split' : undefined}>
        {sides.map((side, at) => {
          const name = at === 0 ? 'left' : 'right'
          return (
            <div
              key={name}
              ref={(element) => {
                if (element) element.scrollLeft = scrolled.current[name]
              }}
              className="lines"
              data-side={name}
              data-last={to === count || undefined}
              onScroll={onScroll}
            >
              <div className="lines-all" style={{ '--columns': pairs ? width[name] : width.all } as CSSProperties}>
                {partsOf(start, to).map(([first, end]) => (
                  <Part key={first} from={first} rows={end - first}>
                    {() =>
                      side.slice(first, end).map((shown, row) => (
                        <Row
                          key={row}
                          shown={shown}
                          numbers={shown ? numbers(at)(shown.line) : []}
                          silent={at === 1 && shown?.line.kind === 'hunk'}
                          pickable={onPick !== null}
                          picked={shown !== null && isIn(range ?? picked, shown.row)}
                          tabStop={shown !== null && shown.row === tabStop && !(pairs && at === 1 && shown.line.kind === 'context')}
                        />
                      ))
                    }
                  </Part>
                ))}
              </div>
            </div>
          )
        })}
      </div>,
    )
  }
  for (const [at, talk] of talks) {
    piece(at + 1)
    from = at + 1
    pieces.push(
      <div key={`talk ${at}`} className="line-talk">
        {talk}
      </div>,
    )
  }
  piece(count)
  return (
    <div className="changes" {...handlers}>
      {pieces}
    </div>
  )
})

const isIn = (range: Range | null, row: number) => range !== null && range.from <= row && row <= range.to

function partsOf(from: number, to: number): [from: number, to: number][] {
  return Array.from({ length: Math.ceil((to - from) / PART) }, (_, at) => [from + at * PART, Math.min(from + (at + 1) * PART, to)])
}

function sidesOf(lines: Line[], pairs: Pair[] | null): Shown[][] {
  if (!pairs) return [lines.map((line, row) => ({ line, row }))]
  const rows = new Map(lines.map((line, row) => [line, row]))
  const shown = (line: Line | null) => line && { line, row: rows.get(line)! }
  return [pairs.map(({ left }) => shown(left)), pairs.map(({ right }) => shown(right))]
}

const rowOf = (target: EventTarget | null) => {
  const row = target instanceof Element ? target.closest<HTMLElement>('.line')?.dataset.row : undefined
  return row === undefined ? null : Number(row)
}
const numberOf = (target: EventTarget | null) => (target instanceof Element ? target.closest<HTMLElement>('.line-pick') : null)

/** Picking lines by their numbers: a click, a tap, dragging, Shift, and the arrow keys. */
function usePicking(lines: Line[], onPick: LinesProps['onPick']) {
  /** While dragging, or while the arrow keys take more lines. */
  const [range, setRange] = useState<Range | null>(null)
  const [focused, setFocused] = useState<number | null>(null)
  /** The first row of the range that the arrow keys make. */
  const anchor = useRef<number | null>(null)
  const pointer = useRef('mouse')
  const dragged = useRef(false)
  /** Ends the dragging, without picking anything. */
  const release = useRef<(() => void) | null>(null)
  useEffect(() => () => release.current?.(), [])
  const firstLine = useMemo(() => lines.findIndex((line) => endOf(line) !== null), [lines])

  const clear = () => {
    anchor.current = null
    setRange(null)
  }

  const onMouseDown = (event: MouseEvent) => {
    const row = rowOf(numberOf(event.target))
    if (row === null || !onPick || pointer.current !== 'mouse' || event.button !== 0) return
    // No selecting of text.
    event.preventDefault()
    if (event.shiftKey) return
    const { currentTarget: root } = event
    let last = row
    const move = (moved: globalThis.MouseEvent) => {
      if (moved.buttons === 0) return end()
      const over = root.contains(moved.target as Node) ? rowOf(moved.target) : null
      if (over === null || over === last) return
      last = over
      setRange(between(lines, row, over))
    }
    const end = () => {
      release.current?.()
      setRange(null)
      if (last === row) return
      // The click that follows isn't one.
      dragged.current = true
      setTimeout(() => (dragged.current = false))
      onPick(between(lines, row, last), row, false)
    }
    release.current?.()
    release.current = () => {
      window.removeEventListener('mousemove', move)
      window.removeEventListener('mouseup', end)
      release.current = null
    }
    window.addEventListener('mousemove', move)
    window.addEventListener('mouseup', end)
  }

  const onClick = (event: MouseEvent) => {
    const row = rowOf(numberOf(event.target))
    if (row === null || !onPick || dragged.current) return
    const byKey = event.detail === 0
    const more = event.shiftKey || (!byKey && pointer.current !== 'mouse')
    onPick((byKey && range) || { from: row, to: row }, row, more)
    clear()
  }

  const onKeyDown = (event: KeyboardEvent) => {
    const number = numberOf(event.target)
    const row = rowOf(number)
    if (!number || row === null) return
    if (event.key === 'Escape' && range) return clear()
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return
    event.preventDefault()
    const side = number.closest<HTMLElement>('.lines')!.dataset.side
    const all = [...number.closest('.changes')!.querySelectorAll<HTMLElement>(`.lines[data-side='${side}'] .line-pick`)]
    const next = all[all.indexOf(number) + (event.key === 'ArrowDown' ? 1 : -1)]
    const nextRow = rowOf(next ?? null)
    if (!next || nextRow === null) return
    if (event.shiftKey) {
      anchor.current ??= row
      setRange(between(lines, anchor.current, nextRow))
    } else clear()
    next.focus()
  }

  const handlers = onPick && {
    onPointerDown: (event: { pointerType: string }) => void (pointer.current = event.pointerType),
    onMouseDown,
    onClick,
    onKeyDown,
    onFocus: (event: { target: EventTarget }) => numberOf(event.target) && setFocused(rowOf(event.target)),
  }
  return { range, tabStop: focused ?? firstLine, handlers }
}

const SIGNS = { added: '+', removed: '-', context: '', hunk: '', note: '' }

type RowProps = { shown: Shown; numbers: (number | null)[]; silent?: boolean; pickable?: boolean; picked?: boolean; tabStop?: boolean }

function Row({ shown, numbers, silent = false, pickable = false, picked = false, tabStop = false }: RowProps) {
  if (!shown) return <div className="line line--none" />
  const { line, row } = shown
  if (line.kind === 'hunk') return <div className="line line--hunk">{silent ? '' : line.text}</div>
  const { kind, text } = line
  const end = endOf(line)
  const cells = numbers.map((number, at) => <span key={at}>{number}</span>)
  return (
    <div className={`line line--${kind}${picked ? ' line--picked' : ''}`} data-row={row}>
      {pickable && end ? (
        <button
          type="button"
          className="line-numbers line-pick"
          tabIndex={tabStop ? 0 : -1}
          aria-label={`Comment on ${end.side === 'old' ? 'removed line' : 'line'} ${end.line}`}
        >
          {cells}
        </button>
      ) : (
        <span className="line-numbers">{cells}</span>
      )}
      <span className="line-sign">{SIGNS[kind]}</span>
      <span className="line-text">
        {text.slice(0, MAX_LINE)}
        {text.length > MAX_LINE && <span className="line-cut">… and {text.length - MAX_LINE} more characters</span>}
      </span>
    </div>
  )
}

/** A few lines by themselves, as those that a comment was about. */
export function FewLines({ lines }: { lines: Line[] }) {
  return (
    <div className="lines few-lines">
      {lines.map((line, row) => (
        <Row key={row} shown={{ line, row }} numbers={[line.new ?? line.old]} />
      ))}
    </div>
  )
}

/** Some rows, drawn only while they're near the window. */
function Part({ from, rows, children }: { from: number; rows: number; children: () => ReactNode }) {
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
    <div ref={element} className="lines-part" data-from={from} data-rows={rows} style={{ height: rows * ROW_PX }}>
      {near && children()}
    </div>
  )
}
