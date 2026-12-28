import { Button, cx, formatTimeAgo, IconButton } from '@brxsys/ui-kit'
import {
  ArrowRight,
  Check,
  CornerLeftUp,
  Link2,
  Lock,
  Plus,
  Trash2,
  X,
} from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'
import { api, type Board, type TaskRef } from '../api'
import { Menu, MenuItem } from '../Menu'
import { TaskPicker } from '../TaskPicker'
import { lookOf, TypeIcon } from '../taskTypes'
import { Activity } from './Activity'
import { columnColor } from './columnColor'
import { DeleteDialog } from './DeleteDialog'
import { Description } from './Description'
import { FilesPanel } from './FilesPanel'
import { Header } from './Header'
import { MoveDialog } from './MoveDialog'
import { FlagNotice, WaitingNotice } from './Notices'
import { ChevronMark, Panel, ParentChip, Prop, Section } from './parts'
import { subtaskProgress } from './progress'
import { Runs } from './Runs'
import type { Filter } from './timeline'
import { TopBar } from './TopBar'
import { useTask, type LoadedTask } from './useTask'

type Props = {
  taskId: number
  /** Every board, for moving the task to another. */
  boards: Board[]
  me: string | null
  live: boolean
  /** Bumped when something may have changed it, to reload. */
  version: number
  onBack: (board: number) => void
  onOpen: (task: number) => void
  /** The task is on another board than the page's: go there. */
  onBoard: (board: number, task: number) => void
  onDeleted: (board: number) => void
}

type Picking = 'parent' | 'dependency' | 'subtask' | null

/** A task as a page: header, description, subtasks and activity, and a rail of its details. */
export function TaskPage({ taskId, version, onBoard, ...rest }: Props) {
  const page = useTask({ taskId, version, onBoard })
  // Kept when another task is opened from this one.
  const [filter, setFilter] = useState<Filter>('All')
  const { task } = page

  useEffect(() => {
    window.scrollTo?.(0, 0)
  }, [taskId])

  if (!task) return <div className="task-page task-page--loading" aria-busy="true" />
  return <LoadedPage page={{ ...page, task }} filter={filter} setFilter={setFilter} {...rest} />
}

type LoadedProps = Omit<Props, 'taskId' | 'version' | 'onBoard'> & {
  page: LoadedTask
  filter: Filter
  setFilter: (filter: Filter) => void
}

/** The page of a loaded task. Opening another one removes it, with the drafts in it. */
function LoadedPage({ page, filter, setFilter, boards, me, live, onBack, onOpen, onDeleted }: LoadedProps) {
  const { task, columns, act } = page
  const [dialog, setDialog] = useState<'move' | 'delete' | null>(null)
  const [picking, setPicking] = useState<Picking>(null)
  const [newSubtask, setNewSubtask] = useState('')
  const subtaskInput = useRef<HTMLInputElement>(null)

  const column = columns.find((c) => c.id === task.column_id)
  const board = boards.find((b) => b.id === task.board_id)
  const doneSubtasks = subtaskProgress(task.subtasks).done

  return (
    <div className="task-page">
      <TopBar page={page} live={live} onBack={() => onBack(task.board_id)} onMove={() => setDialog('move')} onDelete={() => setDialog('delete')} />
      <Header page={page} onOpen={onOpen} />

      <div className="task-columns">
        <div className="task-main">
          {task.flag && <FlagNotice flag={task.flag} onClear={() => void page.clearFlag()} />}
          <WaitingNotice dependencies={task.depends_on} onOpen={onOpen} />
          <Description page={page} />

          <Section
            title="Subtasks"
            count={task.subtasks.length ? `${doneSubtasks} of ${task.subtasks.length} done` : undefined}
            actions={
              <>
                <Button size="sm" variant="ghost" icon={<Link2 />} onClick={() => setPicking('subtask')}>
                  Add existing
                </Button>
                <Button size="sm" variant="soft" icon={<Plus />} onClick={() => subtaskInput.current?.focus()}>
                  New subtask
                </Button>
              </>
            }
          >
            {task.subtasks.length > 0 && <Progress subtasks={task.subtasks} />}
            {picking === 'subtask' && (
              <TaskPicker
                label="Find a task to make a subtask"
                exclude={[task.id, ...task.subtasks.map((s) => s.id), ...(task.parent ? [task.parent.id] : [])]}
                onCancel={() => setPicking(null)}
                onPick={(picked) => {
                  setPicking(null)
                  void act(() => api.updateTask(picked.id, { parent_id: task.id }))
                }}
              />
            )}
            <ul className="subtasks">
              {task.subtasks.map((sub) => (
                <li key={sub.id}>
                  <SubtaskRow task={sub} onOpen={onOpen} onDetach={() => void act(() => api.updateTask(sub.id, { parent_id: null }))} />
                </li>
              ))}
              <li>
                <form
                  className="dashed-row dashed-row--input"
                  onSubmit={(event) => {
                    event.preventDefault()
                    const title = newSubtask.trim()
                    if (title) void act(() => api.createTask({ board_id: task.board_id, title, parent_id: task.id })).then((ok) => ok && setNewSubtask(''))
                  }}
                >
                  <Plus aria-hidden />
                  <input
                    ref={subtaskInput}
                    value={newSubtask}
                    maxLength={200}
                    placeholder="New subtask: type a title, Enter adds it on this board"
                    aria-label="New subtask"
                    onChange={(event) => setNewSubtask(event.target.value)}
                    onKeyDown={(event) => event.key === 'Escape' && (setNewSubtask(''), event.currentTarget.blur())}
                  />
                </form>
              </li>
            </ul>
          </Section>

          <Runs runs={page.runs} onStop={(run) => void page.stopRun(run)} />
          <Activity page={page} me={me} filter={filter} setFilter={setFilter} />
        </div>

        <aside className="task-rail" aria-label="Details">
          <Panel title="Details" className="rail-panel--details">
            <Prop label="Status">
              <Menu
                label="Status"
                buttonClassName="value-chip"
                button={
                  <>
                    <span className="dot" style={{ background: column ? columnColor(column) : undefined }} />
                    {task.column_name}
                    <ChevronMark />
                  </>
                }
              >
                {(close) => (
                  <>
                    {columns.map((c) => (
                      <MenuItem
                        key={c.id}
                        selected={c.id === task.column_id}
                        lead={<span className="dot" style={{ background: columnColor(c) }} />}
                        end={
                          <>
                            {c.done && <span className="done-badge">done</span>}
                            {c.id === task.column_id && <Check aria-hidden className="menu-check" />}
                          </>
                        }
                        onClick={() => {
                          close()
                          if (c.id !== task.column_id) void page.moveTo(c.id)
                        }}
                      >
                        {c.name}
                      </MenuItem>
                    ))}
                    <div className="menu-divider" />
                    <MenuItem lead={<ArrowRight aria-hidden />} onClick={() => (close(), setDialog('move'))}>
                      Move to another board…
                    </MenuItem>
                  </>
                )}
              </Menu>
            </Prop>
            <Prop label="Type">
              <Menu
                label="Type"
                buttonClassName="value-chip"
                button={
                  <>
                    <TypeIcon type={lookOf(task)} />
                    {task.type_name}
                    <ChevronMark />
                  </>
                }
              >
                {(close) =>
                  task.types.map((t) => (
                    <MenuItem
                      key={t.id}
                      selected={t.id === task.type_id}
                      lead={<TypeIcon type={t} />}
                      end={t.id === task.type_id && <Check aria-hidden className="menu-check" />}
                      onClick={() => {
                        close()
                        if (t.id !== task.type_id) void page.setType(t.id)
                      }}
                    >
                      {t.name}
                    </MenuItem>
                  ))
                }
              </Menu>
            </Prop>
            <Prop label="Parent">
              {task.parent ? (
                <span className="parent-value">
                  <ParentChip parent={task.parent} onOpen={onOpen}>
                    <span>{task.parent.title}</span>
                  </ParentChip>
                  <IconButton size="sm" variant="ghost" label="Detach from the parent" icon={<X />} onClick={() => void act(() => api.updateTask(task.id, { parent_id: null }))} />
                </span>
              ) : (
                <Button size="sm" variant="ghost" icon={<CornerLeftUp />} onClick={() => setPicking('parent')}>
                  Set parent
                </Button>
              )}
            </Prop>
            {picking === 'parent' && (
              <TaskPicker
                label="Find the parent task"
                exclude={[task.id, ...task.subtasks.map((s) => s.id)]}
                onCancel={() => setPicking(null)}
                onPick={(picked) => {
                  setPicking(null)
                  void act(() => api.updateTask(task.id, { parent_id: picked.id }))
                }}
              />
            )}
            {task.subtasks.length > 0 && (
              <Prop label="Progress">
                <span className="progress-value">
                  <span className="mini-bar">
                    <span style={{ width: `${(doneSubtasks / task.subtasks.length) * 100}%` }} />
                  </span>
                  {doneSubtasks} / {task.subtasks.length}
                </span>
              </Prop>
            )}
            {/* Under the header's line that says the same, so narrow screens leave them out. */}
            <div className="rail-divider rail-meta" />
            <Prop label="Board" className="rail-meta">
              {board?.name ?? task.board_name}
            </Prop>
            <Prop label="Created" className="rail-meta">
              {task.created_by} · {formatTimeAgo(task.created_at)}
            </Prop>
            <Prop label="Updated" className="rail-meta">
              {formatTimeAgo(task.updated_at)}
            </Prop>
          </Panel>

          <Panel
            title="Dependencies"
            className="rail-panel--dependencies"
            action={<IconButton size="sm" variant="ghost" label="Add a dependency" icon={<Plus />} onClick={() => setPicking('dependency')} />}
          >
            {picking === 'dependency' && (
              <TaskPicker
                label="Find a task it waits on"
                exclude={[task.id, ...task.depends_on.map((d) => d.id)]}
                onCancel={() => setPicking(null)}
                onPick={(picked) => {
                  setPicking(null)
                  void act(() => api.addDependency(task.id, picked.id))
                }}
              />
            )}
            {!task.depends_on.length && !task.blocks.length && picking !== 'dependency' && (
              <p className="muted">Waits on nothing, blocks nothing.</p>
            )}
            {task.depends_on.length > 0 && (
              <>
                <span className="rail-label">Waits on</span>
                {task.depends_on.map((dep) => (
                  <DependencyRow key={dep.id} task={dep} onOpen={onOpen} onRemove={() => void act(() => api.removeDependency(task.id, dep.id))} />
                ))}
              </>
            )}
            {task.blocks.length > 0 && (
              <>
                <span className="rail-label">Blocks</span>
                {task.blocks.map((b) => (
                  <DependencyRow key={b.id} task={b} onOpen={onOpen} />
                ))}
              </>
            )}
          </Panel>

          <FilesPanel page={page} />

          <Button size="sm" variant="ghost" icon={<Trash2 />} className="rail-delete" onClick={() => setDialog('delete')}>
            Delete {task.type_name.toLowerCase()}
          </Button>
        </aside>
      </div>

      <MoveDialog
        open={dialog === 'move'}
        task={task}
        boards={boards}
        onClose={() => setDialog(null)}
        onMove={async (column) => {
          if (await page.moveTo(column)) setDialog(null)
        }}
      />
      <DeleteDialog
        open={dialog === 'delete'}
        task={task}
        onClose={() => setDialog(null)}
        onDelete={async () => {
          if (!(await page.remove())) return
          setDialog(null)
          onDeleted(task.board_id)
        }}
      />
    </div>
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

function DependencyRow({ task, onOpen, onRemove }: { task: TaskRef; onOpen: (id: number) => void; onRemove?: () => void }) {
  return (
    <div className="dep">
      <button type="button" className="dep-open" onClick={() => onOpen(task.id)}>
        <TypeIcon type={lookOf(task)} />
        <span className="dep-text">
          <span className={cx('dep-title', task.done && 'dep-title--done')}>
            <span className="ref-number">#{task.id}</span> {task.title}
          </span>
          <span className="dep-status">
            <span className={cx('dot', task.done ? 'dot--done' : 'dot--open')} />
            {task.column_name}
          </span>
        </span>
      </button>
      {onRemove && <IconButton size="sm" variant="ghost" label={`Stop waiting on #${task.id}`} icon={<X />} onClick={onRemove} className="row-remove" />}
    </div>
  )
}
