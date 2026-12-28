import { cx } from '@brxsys/ui-kit'
import { Diamond } from '@brxsys/ui-kit/icons'
import type { ReactNode } from 'react'
import type { TaskRef } from '../api'

/** A part of the page's main column, with its title and buttons. */
export function Section({
  title,
  count,
  actions,
  className,
  children,
}: {
  title: string
  count?: string
  actions?: ReactNode
  className?: string
  children: ReactNode
}) {
  return (
    <section className={cx('task-section', className)} aria-label={title}>
      <header>
        <h2>
          {title}
          {count && <span className="task-section-count">{count}</span>}
        </h2>
        {actions && <div className="task-section-actions">{actions}</div>}
      </header>
      {children}
    </section>
  )
}

/** A box of the rail. */
export function Panel({ title, action, className, children }: { title: string; action?: ReactNode; className?: string; children: ReactNode }) {
  return (
    <section className={cx('rail-panel', className)} aria-label={title}>
      <header>
        <h2>{title}</h2>
        {action}
      </header>
      {children}
    </section>
  )
}

/** A labelled value in the rail. */
export function Prop({ label, className, children }: { label: string; className?: string; children: ReactNode }) {
  return (
    <div className={cx('prop', className)}>
      <span className="prop-label">{label}</span>
      <span className="prop-value">{children}</span>
    </div>
  )
}

/** The arrow of a value that opens a menu. */
export const ChevronMark = () => (
  <svg className="chevron-mark" viewBox="0 0 24 24" aria-hidden>
    <path d="m6 9 6 6 6-6" />
  </svg>
)

/** The task's parent, which a click opens. */
export function ParentChip({ parent, onOpen, children }: { parent: TaskRef; onOpen: (task: number) => void; children: ReactNode }) {
  return (
    <button type="button" className={cx('parent-chip', `bx-tone-${parent.type_color}`)} onClick={() => onOpen(parent.id)}>
      <Diamond aria-hidden />
      {children}
    </button>
  )
}
