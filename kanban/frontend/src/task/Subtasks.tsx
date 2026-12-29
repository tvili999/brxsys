import { Button, cx, IconButton } from '@brxsys/ui-kit'
import { Check, Link2, Lock, Plus, X } from '@brxsys/ui-kit/icons'
import { useRef } from 'react'
import type { TaskDetail, TaskRef } from '../api'
import { TaskPicker } from '../TaskPicker'
import { lookOf, TypeIcon } from '../taskTypes'
import { Section } from './parts'
import { subtaskProgress } from './progress'
import type { Links } from './useLinks'

/** The subtasks with their progress, and the field for a new one. */
export function Subtasks({ task, links, onOpen }: { task: TaskDetail; links: Links; onOpen: (task: number) => void }) {
  const input = useRef<HTMLInputElement>(null)
  const { done } = subtaskProgress(task.subtasks)
  return (
    <Section
      title="Subtasks"
      count={task.subtasks.length ? `${done} of ${task.subtasks.length} done` : undefined}
      actions={
        <>
          <Button size="sm" variant="ghost" icon={<Link2 />} onClick={() => links.pick('subtask')}>
            Add existing
          </Button>
          <Button size="sm" variant="soft" icon={<Plus />} onClick={() => input.current?.focus()}>
            New subtask
          </Button>
        </>
      }
    >
      {task.subtasks.length > 0 && <Progress subtasks={task.subtasks} />}
      {links.picking === 'subtask' && (
        <TaskPicker
          label="Find a task to make a subtask"
          exclude={[task.id, ...task.subtasks.map((s) => s.id), ...(task.parent ? [task.parent.id] : [])]}
          onCancel={links.cancelPicking}
          onPick={links.link}
        />
      )}
      <ul className="subtasks">
        {task.subtasks.map((sub) => (
          <li key={sub.id}>
            <SubtaskRow task={sub} onOpen={onOpen} onDetach={() => links.detachSubtask(sub.id)} />
          </li>
        ))}
        <li>
          <form
            className="dashed-row dashed-row--input"
            onSubmit={(event) => {
              event.preventDefault()
              void links.createSubtask()
            }}
          >
            <Plus aria-hidden />
            <input
              ref={input}
              value={links.newSubtask}
              maxLength={200}
              placeholder="New subtask: type a title, Enter adds it on this board"
              aria-label="New subtask"
              onChange={(event) => links.setNewSubtask(event.target.value)}
              onKeyDown={(event) => event.key === 'Escape' && (links.setNewSubtask(''), event.currentTarget.blur())}
            />
          </form>
        </li>
      </ul>
    </Section>
  )
}

/** Done, in progress and waiting subtasks, as a bar and a legend. */
function Progress({ subtasks }: { subtasks: TaskRef[] }) {
  const { total, done, waiting, open } = subtaskProgress(subtasks)
  const parts = [
    { n: done, label: 'done', className: 'seg--done' },
    { n: open, label: 'to do or in progress', className: 'seg--open' },
    { n: waiting, label: 'waiting', className: 'seg--waiting' },
  ]
  return (
    <div className="progress">
      <div className="progress-bar" role="img" aria-label={`${done} of ${total} done`}>
        {parts.map((p) => p.n > 0 && <span key={p.label} className={p.className} style={{ flexGrow: p.n }} />)}
      </div>
      <div className="progress-legend">
        {parts.map(
          (p) =>
            p.n > 0 && (
              <span key={p.label}>
                <span className={cx('legend-dot', p.className)} />
                {p.n} {p.label}
              </span>
            ),
        )}
      </div>
    </div>
  )
}

function SubtaskRow({ task, onOpen, onDetach }: { task: TaskRef; onOpen: (id: number) => void; onDetach: () => void }) {
  const waiting = !task.done && task.waiting_on > 0
  return (
    <div className={cx('subtask', task.done && 'subtask--done')}>
      <button type="button" className="subtask-open" onClick={() => onOpen(task.id)}>
        <span className={cx('tick', task.done && 'tick--done')} aria-label={task.done ? 'done' : 'not done'} role="img">
          {task.done && <Check aria-hidden />}
        </span>
        <TypeIcon type={lookOf(task)} />
        <span className="subtask-title">
          <span className="ref-number">#{task.id}</span> {task.title}
        </span>
        {waiting && (
          <span className="waits-chip">
            <Lock aria-hidden />
            waits on {task.waiting_on}
          </span>
        )}
        <span className={cx('status-pill', task.done ? 'status-pill--done' : waiting ? 'status-pill--idle' : 'status-pill--open')}>
          {task.column_name}
        </span>
      </button>
      <IconButton size="sm" variant="ghost" label={`Detach #${task.id}`} icon={<X />} onClick={onDetach} className="row-remove" />
    </div>
  )
}
