import { formatTimeAgo } from '@brxsys/ui-kit'
import { lookOf, TypeIcon } from '../taskTypes'
import { ParentChip } from './parts'
import type { LoadedTask } from './useTask'

/** The task's parent, type and title, which is edited in place. */
export function Header({ page, onOpen }: { page: LoadedTask; onOpen: (task: number) => void }) {
  const { task, title, setTitle, startTitle, saveTitle, resetTitle } = page
  return (
    <header className="task-header">
      {task.parent && (
        <ParentChip parent={task.parent} onOpen={onOpen}>
          {task.parent.title}
        </ParentChip>
      )}
      <div className="task-title-row">
        <TypeIcon type={lookOf(task)} className="type-icon--large" />
        <textarea
          className="task-title"
          value={title}
          rows={1}
          maxLength={200}
          aria-label="Title"
          onFocus={startTitle}
          onChange={(event) => setTitle(event.target.value.replace(/\n/g, ' '))}
          onBlur={saveTitle}
          onKeyDown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault()
              event.currentTarget.blur()
            }
            if (event.key === 'Escape') {
              event.preventDefault()
              resetTitle()
              event.currentTarget.blur()
            }
          }}
        />
      </div>
      <p className="task-meta">
        #{task.id} · added by {task.created_by} {formatTimeAgo(task.created_at)}
        {task.updated_at !== task.created_at && ` · updated ${formatTimeAgo(task.updated_at)}`}
      </p>
    </header>
  )
}
