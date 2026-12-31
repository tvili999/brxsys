import { cx } from '@brxsys/ui-kit'
import { memo, useEffect, useMemo, useRef, type CSSProperties, type MouseEvent } from 'react'
import { drawRows, laneAt, type Sizes } from './graphDrawing'
import { rowAt, topOf, type Places, type Range } from './graphPlaces'
import type { Row } from './lanes'

const ROWS_IN_A_PART = 32

type GraphLanesProps = {
  rows: Row[]
  places: Places
  range: Range
  sizes: Sizes
  seenPx: number
  wholePx: number
  lookingAt: number
  onPick: (id: string) => void
}

export function GraphLanes({ rows, places, range, sizes, seenPx, wholePx, lookingAt, onPick }: GraphLanesProps) {
  const box = useRef<HTMLDivElement>(null)
  const bar = useRef<HTMLDivElement>(null)
  const isCut = wholePx > seenPx
  const dotAt = rows[lookingAt] ? laneAt(sizes, rows[lookingAt].lane) : null

  useEffect(() => {
    if (!isCut || dotAt === null || !box.current) return
    const { scrollLeft } = box.current
    const last = scrollLeft + seenPx - 2 * sizes.sidePx
    if (dotAt < scrollLeft + sizes.sidePx) box.current.scrollLeft = dotAt - sizes.sidePx
    else if (dotAt > last) box.current.scrollLeft = scrollLeft + dotAt - last
  }, [isCut, dotAt, seenPx, sizes])

  const pick = (event: MouseEvent<HTMLDivElement>) => {
    const y = event.clientY - event.currentTarget.getBoundingClientRect().top
    const index = rowAt(places, y)
    if (rows[index] && y < topOf(places, index) + places.rowPx) onPick(rows[index].commit.id)
  }

  const parts = []
  for (let part = Math.floor(range.from / ROWS_IN_A_PART); part * ROWS_IN_A_PART < range.to; part++) parts.push(part * ROWS_IN_A_PART)
  return (
    <>
      <div
        ref={box}
        className={cx('graph-lanes', isCut && 'graph-lanes--cut')}
        aria-hidden
        tabIndex={-1}
        onClick={pick}
        onScroll={(event) => {
          if (bar.current) bar.current.scrollLeft = event.currentTarget.scrollLeft
        }}
      >
        <div className="graph-lanes-whole" style={{ width: wholePx }}>
          {parts.map((from) => (
            <LanesPart
              key={from}
              rows={rows}
              from={from}
              top={topOf(places, from)}
              sizes={sizes}
              width={wholePx}
              openedAt={places.openedAt >= from && places.openedAt < from + ROWS_IN_A_PART ? places.openedAt - from : -1}
              gap={places.gap}
            />
          ))}
        </div>
      </div>
      {isCut && (
        <div
          ref={bar}
          className="graph-lanes-bar"
          aria-hidden
          tabIndex={-1}
          onScroll={(event) => {
            if (box.current) box.current.scrollLeft = event.currentTarget.scrollLeft
          }}
        >
          <div style={{ width: wholePx }} />
        </div>
      )}
    </>
  )
}

type LanesPartProps = { rows: Row[]; from: number; top: number; sizes: Sizes; width: number; openedAt: number; gap: number }

const LanesPart = memo(function LanesPart({ rows, from, top, sizes, width, openedAt, gap }: LanesPartProps) {
  const { height, paths, dots } = useMemo(() => drawRows(rows.slice(from, from + ROWS_IN_A_PART), sizes, openedAt, gap), [rows, from, sizes, openedAt, gap])
  return (
    <svg className="graph-part" width={width} height={height} style={{ '--top': `${top}px` } as CSSProperties}>
      {paths.map(({ color, path }) => (
        <path key={color} className={`graph-color--${color}`} d={path} />
      ))}
      {dots.map(({ id, x, y, color, isMerge }, index) => (
        <g key={id} className={cx('graph-dot', `graph-color--${color}`, isMerge && 'graph-dot--merge')}>
          {index === openedAt && <circle className="graph-dot-ring" cx={x} cy={y} r={8} />}
          <circle cx={x} cy={y} r={4.5} />
        </g>
      ))}
    </svg>
  )
})
