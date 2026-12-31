import { SquareKanban } from '@brxsys/ui-kit/icons'
import { useCallback, useRef, useState } from 'react'
import type { Task } from './tasks'
import { useCloseOutside } from './useCloseOutside'

export function TaskLinks({ tasks }: { tasks: Task[] | undefined }) {
  if (!tasks?.length) return null
  const [first, ...others] = tasks
  return (
    <span className="tasks">
      <a className="task-link" href={first.href} target="_top" title={`${first.title} (${first.board})`}>
        <SquareKanban aria-hidden />
        <span className="bx-visually-hidden">Task </span>
        <strong>#{first.id}</strong>
        <span className="task-column">{first.column}</span>
      </a>
      {others.length > 0 && <OtherTasks tasks={others} />}
    </span>
  )
}

function OtherTasks({ tasks }: { tasks: Task[] }) {
  const [isOpen, setOpen] = useState(false)
  const root = useRef<HTMLSpanElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  const close = useCallback(() => setOpen(false), [])
  useCloseOutside(root, isOpen, close)
  return (
    <span
      ref={root}
      className="tasks-others"
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || !isOpen) return
        event.stopPropagation()
        button.current?.focus({ preventScroll: true })
        close()
      }}
    >
      <button ref={button} type="button" className="tasks-more" aria-expanded={isOpen} aria-label={`${tasks.length} more ${tasks.length === 1 ? 'task' : 'tasks'}`} onClick={() => setOpen(!isOpen)}>
        +{tasks.length}
      </button>
      {isOpen && (
        <ul className="tasks-popover" aria-label="More tasks">
          {tasks.map(({ id, title, column, href }) => (
            <li key={id}>
              <a href={href} target="_top">
                <strong>#{id}</strong>
                <span className="tasks-title">{title}</span>
                <span className="task-column">{column}</span>
              </a>
            </li>
          ))}
        </ul>
      )}
    </span>
  )
}
