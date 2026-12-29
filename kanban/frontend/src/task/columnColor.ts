import type { Column } from '../api'

/** A column's colour: done ones green, the first grey (not started), the rest blue (in progress). */
export const columnColor = (column: Pick<Column, 'done' | 'position'>) =>
  column.done ? 'var(--bx-green)' : column.position === 0 ? 'var(--status-idle)' : 'var(--bx-blue)'
