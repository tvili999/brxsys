import { cx } from '@brxsys/ui-kit'
import { useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
import { DEFAULT_SPLIT, MAX_SPLIT, MIN_SPLIT, SPLIT_STEP, clampSplit, loadSplit, saveSplit, splitAt } from './split'

/**
 * Two panes side by side with a divider between them, dragged with the pointer or moved with the
 * arrow keys (Home and End to the ends, a double click back to where it starts). Where it's left is
 * kept. While dragging, the panes' iframes don't take the pointer, or the drag would stop at them.
 *
 * With `stacked` (on a phone), the panes lie on top of each other and only that one shows, without
 * the divider. The other stays there, hidden, keeping its size. Both ways are the same elements,
 * so switching between them (a resize across the breakpoint, a rotation) keeps the panes' iframes
 * and what's in them.
 */
export function Split({
  left,
  right,
  label,
  stacked,
}: {
  left: ReactNode
  right: ReactNode
  label: string
  stacked?: 'left' | 'right'
}) {
  const box = useRef<HTMLDivElement>(null)
  const [split, setSplit] = useState(loadSplit)
  const [dragging, setDragging] = useState(false)

  const change = (value: number) => {
    const next = clampSplit(value)
    setSplit(next)
    saveSplit(next)
  }

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return
    event.preventDefault()
    event.currentTarget.setPointerCapture(event.pointerId)
    event.currentTarget.focus()
    setDragging(true)
  }
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragging || !box.current) return
    const rect = box.current.getBoundingClientRect()
    setSplit(splitAt(event.clientX, rect.left, rect.width))
  }
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragging) return
    setDragging(false)
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId)
    }
    saveSplit(split)
  }
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const moves: Record<string, number> = {
      ArrowLeft: split - SPLIT_STEP,
      ArrowRight: split + SPLIT_STEP,
      Home: MIN_SPLIT,
      End: MAX_SPLIT,
    }
    if (!(event.key in moves)) return
    event.preventDefault()
    change(moves[event.key])
  }

  const percent = Math.round(split * 100)
  return (
    <div
      ref={box}
      className={cx('split', dragging && 'split--dragging', stacked && 'split--stacked')}
      style={stacked ? undefined : { gridTemplateColumns: `minmax(0, ${split}fr) auto minmax(0, ${1 - split}fr)` }}
    >
      <div className="split-pane" data-away={stacked === 'right' || undefined}>
        {left}
      </div>
      <div
        className="split-divider"
        role="separator"
        aria-orientation="vertical"
        aria-label={label}
        aria-valuemin={MIN_SPLIT * 100}
        aria-valuemax={MAX_SPLIT * 100}
        aria-valuenow={percent}
        aria-valuetext={`${percent}%`}
        tabIndex={0}
        hidden={stacked !== undefined}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onLostPointerCapture={() => setDragging(false)}
        onKeyDown={onKeyDown}
        onDoubleClick={() => change(DEFAULT_SPLIT)}
      />
      <div className="split-pane" data-away={stacked === 'left' || undefined}>
        {right}
      </div>
    </div>
  )
}
