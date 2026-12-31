import { cx } from '@brxsys/ui-kit'
import type { Drag } from './useDrag'
import './dock.css'

export function TopLevelDrop({ drag }: { drag: Drag }) {
  return (
    <div className={cx('tree-dock top-level-drop', drag.isOver(null) && 'top-level-drop--over')} {...drag.target(null)}>
      Drop here to move to the top level
    </div>
  )
}
