import type { KeyboardEvent } from 'react'
import { step, type Height } from './sheet'

const NAMES: Record<Height, string> = { bar: 'Only a bar', half: 'Half of the page', full: 'Nearly the whole page' }
const VALUES: Record<Height, number> = { bar: 0, half: 1, full: 2 }
/** Where a tap on the handle goes. */
const TAPPED: Record<Height, Height> = { bar: 'half', half: 'full', full: 'half' }

/** The sheet's handle, for a tap and the keyboard. */
export function Grip({ height, onChange }: { height: Height; onChange: (height: Height) => void }) {
  const onKeyDown = (event: KeyboardEvent) => {
    const next = {
      ArrowUp: step(height, 1),
      ArrowDown: step(height, -1),
      Home: 'bar',
      End: 'full',
      Enter: TAPPED[height],
      ' ': TAPPED[height],
    }[event.key] as Height | undefined
    if (!next || event.altKey || event.ctrlKey || event.metaKey) return
    event.preventDefault()
    onChange(next)
  }
  return (
    <div
      className="voice-handle"
      role="slider"
      tabIndex={0}
      aria-label="Height of the voice panel"
      aria-orientation="vertical"
      aria-valuemin={0}
      aria-valuemax={2}
      aria-valuenow={VALUES[height]}
      aria-valuetext={NAMES[height]}
      onClick={() => onChange(TAPPED[height])}
      onKeyDown={onKeyDown}
    />
  )
}
