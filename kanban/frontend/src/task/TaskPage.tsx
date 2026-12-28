import { Avatar, Button, copyText, cx, formatBytes, formatTimeAgo, IconButton, Modal, Pill, Select, useToast } from '@brxsys/ui-kit'
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CornerLeftUp,
  Diamond,
  Ellipsis,
  FileText,
  Flag,
  Link2,
  Lock,
  Pencil,
  Plus,
  SquareArrowOutUpRight,
  Terminal,
  Trash2,
  X,
} from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import {
  api,
  attachmentBlob,
  type Attachment,
  type Board,
  type BoardEvent,
  type Column,
  type Comment,
  type Run,
  type RunStep,
  type TaskDetail,
  type TaskRef,
} from '../api'
import { Markdown } from '../Markdown'
import { MarkdownEditor } from '../MarkdownEditor'
import { Menu, MenuItem } from '../Menu'
import { openAttachment } from '../preview'
import { TaskPicker } from '../TaskPicker'
import { lookOf, TypeIcon } from '../taskTypes'
import { columnColor } from './columnColor'
import { subtaskProgress } from './progress'
import { FILTERS, timeline, type Filter, type TimelineItem } from './timeline'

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
export function TaskPage({ taskId, boards, me, live, version, onBack, onOpen, onBoard, onDeleted }: Props) {
  const toast = useToast()
  const [task, setTask] = useState<TaskDetail | null>(null)
  const [columns, setColumns] = useState<Column[]>([])
  const [events, setEvents] = useState<BoardEvent[]>([])
  const [runs, setRuns] = useState<Run[]>([])
  const [title, setTitle] = useState('')
  const [description, setDescription] = useState<string | null>(null)
  const [picking, setPicking] = useState<Picking>(null)
  const [newSubtask, setNewSubtask] = useState('')
  const [comment, setComment] = useState('')
  const [editingComment, setEditingComment] = useState<{ id: number; body: string } | null>(null)
  const [filter, setFilter] = useState<Filter>('All')
  const [moving, setMoving] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const titleFocused = useRef(false)
  const subtaskInput = useRef<HTMLInputElement>(null)

  const fail = (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })

  // Another task opened: start fresh.
  useEffect(() => {
    setTask(null)
    setDescription(null)
    setPicking(null)
    setNewSubtask('')
    setComment('')
    setEditingComment(null)
    setConfirmDelete(false)
    window.scrollTo?.(0, 0)
  }, [taskId])

  const load = async () => {
    const [loaded, history, taskRuns] = await Promise.all([api.task(taskId), api.taskEvents(taskId), api.runs(taskId)])
    setTask(loaded)
    setEvents(history)
    setRuns(taskRuns)
    if (!titleFocused.current) setTitle(loaded.title)
    return loaded
  }

  useEffect(() => {
    let live = true
    load().then(
      (loaded) => live && onBoard(loaded.board_id, loaded.id),
      (err) => live && fail(err),
    )
    return () => {
      live = false
    }
  }, [taskId, version]) // eslint-disable-line react-hooks/exhaustive-deps

  const boardId = task?.board_id
  useEffect(() => {
    if (boardId === undefined) return
    let live = true
    api.board(boardId).then((view) => live && setColumns(view.columns), fail)
    return () => {
      live = false
    }
  }, [boardId, version]) // eslint-disable-line react-hooks/exhaustive-deps

  /** Runs a change, then reloads the task. */
  const act = async (change: () => Promise<unknown>) => {
    try {
      await change()
      await load()
      return true
    } catch (err) {
      fail(err)
      return false
    }
  }

  if (!task) return <div className="task-page task-page--loading" aria-busy="true" />

  const saveTitle = () => {
    titleFocused.current = false
    const next = title.trim().replace(/\s+/g, ' ')
    if (!next) setTitle(task.title)
    else if (next !== task.title) void act(() => api.updateTask(task.id, { title: next }))
  }
  const saveDescription = () =>
    description !== null && void act(() => api.updateTask(task.id, { description })).then((ok) => ok && setDescription(null))
  const sendComment = () =>
    comment.trim() && void act(() => api.comment(task.id, comment)).then((ok) => ok && setComment(''))

  const copyLink = () => {
    // The shell's address, which opens the task in the system; the frame's own if it's not
    // reachable.
    let url = window.location.href
    try {
      url = window.parent.location.href
    } catch {
      // Another origin: keep the frame's.
    }
    void copyText(url).then(() => toast({ tone: 'green', message: 'Link copied' }), fail)
  }

  const column = columns.find((c) => c.id === task.column_id)
  const board = boards.find((b) => b.id === task.board_id)
  const waiting = task.depends_on.filter((d) => !d.done)
  const comments = task.comments.length
  const doneSubtasks = subtaskProgress(task.subtasks).done

  return (
    <div className="task-page">
      <div className="task-top">
        <button type="button" className="task-back" onClick={() => onBack(task.board_id)}>
          <ArrowLeft aria-hidden />
          <span className="task-back-board">{task.board_name}</span>
          <span className="task-back-sep">/</span>
          <strong>#{task.id}</strong>
        </button>
        <div className="task-top-actions">
          <Pill className="task-top-wide" tone={live ? 'green' : 'neutral'} dot title={live ? 'Changes show up live' : 'Reconnecting'}>
            {live ? 'Live' : 'Offline'}
          </Pill>
          {/* On phones the pill and "Copy link" make room: the link is copied from the "⋯" menu. */}
          <Button size="sm" variant="ghost" icon={<Link2 />} className="task-top-wide" onClick={copyLink}>
            Copy link
          </Button>
          <Menu label="More" button={<Ellipsis aria-hidden />} buttonClassName="icon-round">
            {(close) => (
              <>
                <MenuItem role="menuitem" aria-checked={undefined} lead={<Link2 aria-hidden />} className="menu-item--phone" onClick={() => (close(), copyLink())}>
                  Copy link
                </MenuItem>
                <MenuItem lead={<ArrowRight aria-hidden />} onClick={() => (close(), setMoving(true))}>
                  Move to another board…
                </MenuItem>
                <MenuItem lead={<Trash2 aria-hidden />} className="menu-item--danger" onClick={() => (close(), setConfirmDelete(true))}>
                  Delete task
                </MenuItem>
              </>
            )}
          </Menu>
        </div>
      </div>

      <header className="task-header">
        {task.parent && (
          <button type="button" className={cx('parent-chip', `bx-tone-${task.parent.type_color}`)} onClick={() => onOpen(task.parent!.id)}>
            <Diamond aria-hidden />
            {task.parent.title}
          </button>
        )}
        <div className="task-title-row">
          <TypeIcon type={lookOf(task)} className="type-icon--large" />
          <textarea
            className="task-title"
            value={title}
            rows={1}
            maxLength={200}
            aria-label="Title"
            onFocus={() => (titleFocused.current = true)}
            onChange={(event) => setTitle(event.target.value.replace(/\n/g, ' '))}
            onBlur={saveTitle}
            onKeyDown={(event) => {
              if (event.key === 'Enter') {
                event.preventDefault()
                event.currentTarget.blur()
              }
              if (event.key === 'Escape') {
                event.preventDefault()
                setTitle(task.title)
                titleFocused.current = false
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

      <div className="task-columns">
        <div className="task-main">
          {task.flag && (
            <div className="flagged" role="status">
              <Flag aria-hidden />
              <p>{task.flag}</p>
              <Button size="sm" variant="ghost" onClick={() => void act(() => api.clearFlag(task.id))}>
                Clear
              </Button>
            </div>
          )}
          {waiting.length > 0 && (
            <div className="waiting" role="status">
              <Lock aria-hidden />
              <p>
                {waiting.length === 1 ? (
                  <>
                    <strong>Waits on #{waiting[0].id}</strong> {waiting[0].title}, still in {waiting[0].column_name}.
                  </>
                ) : (
                  <>
                    <strong>Waits on {waiting.length} tasks:</strong> {waiting.map((w) => `#${w.id}`).join(', ')}.
                  </>
                )}{' '}
                It can start once {waiting.length === 1 ? 'that’s' : 'they’re'} done.
              </p>
              <Button size="sm" onClick={() => onOpen(waiting[0].id)}>
                Open #{waiting[0].id}
              </Button>
            </div>
          )}

          <Section
            className="task-section--description"
            title="Description"
            actions={
              description === null &&
              task.description.trim() && (
                <Button size="sm" variant="ghost" icon={<Pencil />} onClick={() => setDescription(task.description)}>
                  Edit
                </Button>
              )
            }
          >
            {description !== null ? (
              <MarkdownEditor
                label="Description"
                taskId={task.id}
                attachments={task.attachments}
                value={description}
                onChange={setDescription}
                autoFocus
                focused
                rows={8}
                placeholder="What, why, and what done looks like. Paste screenshots straight in."
                onError={(message) => toast({ tone: 'rose', message })}
                onSubmit={saveDescription}
                actions={
                  <>
                    <Button size="sm" variant="ghost" onClick={() => setDescription(null)}>
                      Cancel
                    </Button>
                    <Button size="sm" variant="primary" onClick={saveDescription}>
                      Save
                    </Button>
                  </>
                }
              />
            ) : task.description.trim() ? (
              <div className="task-description" onDoubleClick={() => setDescription(task.description)}>
                <Markdown text={task.description} files={task.attachments} />
              </div>
            ) : (
              <button type="button" className="dashed-row" onClick={() => setDescription('')}>
                <Plus aria-hidden />
                Add a description: what, why, and what done looks like
              </button>
            )}
          </Section>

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

          {runs.length > 0 && (
            <Section className="task-section--runs" title="Automation runs" count={`${runs.length}`}>
              <ul className="runs">
                {runs.map((run) => (
                  <li key={run.id}>
                    <RunItem run={run} onStop={() => void act(() => api.stopRun(run.id))} />
                  </li>
                ))}
              </ul>
            </Section>
          )}

          <Section
            className="task-section--activity"
            title="Activity"
            count={`${comments} ${comments === 1 ? 'comment' : 'comments'}`}
            actions={
              <div className="segmented" role="tablist" aria-label="Show">
                {FILTERS.map((f) => (
                  <button key={f} type="button" role="tab" aria-selected={filter === f} onClick={() => setFilter(f)}>
                    {f}
                  </button>
                ))}
              </div>
            }
          >
            <Timeline
              items={timeline(task.comments, events, filter)}
              me={me}
              taskId={task.id}
              files={task.attachments}
              editing={editingComment}
              setEditing={setEditingComment}
              onSave={(id, body) => void act(() => api.updateComment(id, body)).then((ok) => ok && setEditingComment(null))}
              onDelete={(id) => void act(() => api.deleteComment(id))}
              onError={(message) => toast({ tone: 'rose', message })}
            />
            <MarkdownEditor
              compact
              label="New comment"
              taskId={task.id}
              value={comment}
              onChange={setComment}
              rows={2}
              placeholder="Write a comment…"
              onError={(message) => toast({ tone: 'rose', message })}
              onSubmit={sendComment}
              actions={
                <Button size="sm" variant="primary" disabled={!comment.trim()} onClick={sendComment}>
                  Comment
                </Button>
              }
            />
          </Section>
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
                          if (c.id !== task.column_id) void act(() => api.moveTask(task.id, c.id, Number.MAX_SAFE_INTEGER))
                        }}
                      >
                        {c.name}
                      </MenuItem>
                    ))}
                    <div className="menu-divider" />
                    <MenuItem lead={<ArrowRight aria-hidden />} onClick={() => (close(), setMoving(true))}>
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
                        if (t.id !== task.type_id) void act(() => api.updateTask(task.id, { type_id: t.id }))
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
                  <button type="button" className={cx('parent-chip', `bx-tone-${task.parent.type_color}`)} onClick={() => onOpen(task.parent!.id)}>
                    <Diamond aria-hidden />
                    <span>{task.parent.title}</span>
                  </button>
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

          <Files task={task} act={act} onError={fail} />

          <Button size="sm" variant="ghost" icon={<Trash2 />} className="rail-delete" onClick={() => setConfirmDelete(true)}>
            Delete {task.type_name.toLowerCase()}
          </Button>
        </aside>
      </div>

      <MoveDialog
        open={moving}
        task={task}
        boards={boards}
        onClose={() => setMoving(false)}
        onMove={async (columnId) => {
          const ok = await act(() => api.moveTask(task.id, columnId, Number.MAX_SAFE_INTEGER))
          if (ok) setMoving(false)
        }}
      />
      <Modal
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        icon={<Trash2 />}
        tone="rose"
        title={`Delete #${task.id}?`}
        description={`“${task.title}”, its comments and files are deleted.${task.subtasks.length ? ' Its subtasks stay, as tasks of their own.' : ''}`}
        actions={
          <>
            <Button variant="ghost" onClick={() => setConfirmDelete(false)}>
              Keep it
            </Button>
            <Button
              variant="danger"
              onClick={async () => {
                try {
                  await api.deleteTask(task.id)
                  setConfirmDelete(false)
                  toast({ tone: 'green', message: `Deleted #${task.id} “${task.title}”` })
                  onDeleted(task.board_id)
                } catch (err) {
                  fail(err)
                }
              }}
            >
              Delete task
            </Button>
          </>
        }
      />
    </div>
  )
}

const runTone = { running: 'blue', succeeded: 'green', failed: 'rose', stopped: 'neutral' } as const
const stepTone = { ...runTone, queued: 'neutral', waiting: 'peach' } as const

/** A run: how it went, and its steps with their sessions. */
function RunItem({ run, onStop }: { run: Run; onStop: () => void }) {
  return (
    <div className={cx('run', `run--${run.status}`)} aria-label={`Run ${run.id}`}>
      <div className="run-head">
        <Pill tone={runTone[run.status]}>{run.status}</Pill>
        <span className="run-title">
          Run {run.id} · {run.column_name}
        </span>
        <span className="run-when">
          {run.username} · {formatTimeAgo(run.started_at)}
        </span>
        {run.status === 'running' && (
          <Button size="sm" variant="ghost" onClick={onStop}>
            Stop
          </Button>
        )}
      </div>
      {run.reason && run.status !== 'running' && <p className="run-reason">{run.reason}</p>}
      {run.steps.length > 0 && (
        <ol className="run-steps">
          {run.steps.map((step) => (
            <li key={step.id}>
              <StepRow step={step} />
            </li>
          ))}
        </ol>
      )}
    </div>
  )
}

function StepRow({ step }: { step: RunStep }) {
  const session =
    step.session_id !== null && step.agent && !step.session_removed ? `/pages/${step.agent}/#${step.session_id}` : null
  // A script step has a run in the scripts package rather than a session.
  const scriptRun = step.kind === 'script' && step.script_package && step.script_run_id !== null ? `/pages/${step.script_package}/#/runs/${step.script_run_id}` : null
  return (
    <div className="run-step">
      <span className={cx('step-dot', `bx-tone-${stepTone[step.status]}`)} aria-hidden />
      <span className="step-name">
        {step.name}
        {step.round > 1 && <span className="step-round"> · round {step.round}</span>}
        {step.nudges > 0 && (
          <span className="step-round" title="The watchdog told it to go on after it stopped without reporting">
            {' '}
            · {step.nudges} {step.nudges === 1 ? 'nudge' : 'nudges'}
          </span>
        )}
      </span>
      <span className="step-status">{step.status}</span>
      {session ? (
        <a className="step-session" href={session} target="_top" title={`Open session ${step.session_id}`}>
          <SquareArrowOutUpRight aria-hidden />
          {step.session_id}
        </a>
      ) : (
        step.session_id !== null && <span className="step-session step-session--gone">{step.session_id}</span>
      )}
      {scriptRun && (
        <a className="step-session" href={scriptRun} target="_top" title={`Open the script's run ${step.script_run_id}`}>
          <Terminal aria-hidden />
          {step.script_run_id}
        </a>
      )}
      {step.summary && <p className="step-summary">{step.summary}</p>}
    </div>
  )
}

const ChevronMark = () => (
  <svg className="chevron-mark" viewBox="0 0 24 24" aria-hidden>
    <path d="m6 9 6 6 6-6" />
  </svg>
)

function Section({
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

function Panel({ title, action, className, children }: { title: string; action?: ReactNode; className?: string; children: ReactNode }) {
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

function Prop({ label, className, children }: { label: string; className?: string; children: ReactNode }) {
  return (
    <div className={cx('prop', className)}>
      <span className="prop-label">{label}</span>
      <span className="prop-value">{children}</span>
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

type Editing = { id: number; body: string } | null

/** Comments and history, oldest first. */
function Timeline({ items, ...rest }: { items: TimelineItem[] } & Omit<CommentProps, 'comment'>) {
  if (!items.length) return <p className="muted">Nothing here yet.</p>
  return (
    <ol className="timeline">
      {items.map((item) =>
        item.kind === 'comment' ? (
          <CommentItem key={item.key} comment={item.comment} {...rest} />
        ) : (
          <li key={item.key} className="history">
            <span className="history-dot" />
            <span>
              <strong>{item.event.actor}</strong> {item.event.summary}
            </span>
            <time dateTime={item.event.at}>· {formatTimeAgo(item.event.at)}</time>
          </li>
        ),
      )}
    </ol>
  )
}

type CommentProps = {
  comment: Comment
  me: string | null
  taskId: number
  /** The task's files, for its attachments in the comment to open with. */
  files: Attachment[]
  editing: Editing
  setEditing: (editing: Editing) => void
  onSave: (id: number, body: string) => void
  onDelete: (id: number) => void
  onError: (message: string) => void
}

function CommentItem({ comment, me, taskId, files, editing, setEditing, onSave, onDelete, onError }: CommentProps) {
  const draft = editing?.id === comment.id ? editing.body : null
  return (
    <li className="comment">
      <Avatar name={comment.author} size={30} />
      <div className="comment-bubble">
        <div className="comment-head">
          <strong>{comment.author}</strong>
          <time dateTime={comment.created_at}>{formatTimeAgo(comment.created_at)}</time>
          {comment.updated_at !== comment.created_at && <span>edited</span>}
          {comment.author === me && draft === null && (
            <span className="comment-actions">
              <IconButton size="sm" variant="ghost" label="Edit comment" icon={<Pencil />} onClick={() => setEditing({ id: comment.id, body: comment.body })} />
              <IconButton size="sm" variant="ghost" label="Delete comment" icon={<Trash2 />} onClick={() => onDelete(comment.id)} />
            </span>
          )}
        </div>
        {draft !== null ? (
          <MarkdownEditor
            compact
            focused
            label="Edit comment"
            taskId={taskId}
            value={draft}
            onChange={(body) => setEditing({ id: comment.id, body })}
            rows={3}
            autoFocus
            onError={onError}
            onSubmit={() => onSave(comment.id, draft)}
            actions={
              <>
                <Button size="sm" variant="ghost" onClick={() => setEditing(null)}>
                  Cancel
                </Button>
                <Button size="sm" variant="primary" disabled={!draft.trim()} onClick={() => onSave(comment.id, draft)}>
                  Save
                </Button>
              </>
            }
          />
        ) : (
          <Markdown text={comment.body} files={files} />
        )}
      </div>
    </li>
  )
}

/** The task's files: images as thumbnails, others as rows. A click opens one in the file viewer. */
function Files({ task, act, onError }: { task: TaskDetail; act: (change: () => Promise<unknown>) => Promise<boolean>; onError: (err: unknown) => void }) {
  const input = useRef<HTMLInputElement>(null)
  const [busy, setBusy] = useState(false)
  const images = task.attachments.filter((a) => a.content_type.startsWith('image/'))
  const others = task.attachments.filter((a) => !a.content_type.startsWith('image/'))
  // In the order they're shown, so ←/→ in the viewer goes through them the same way.
  const open = (file: Attachment) => openAttachment([...images, ...others], file.id).catch(onError)
  return (
    <Panel
      title="Files"
      className="rail-panel--files"
      action={<IconButton size="sm" variant="ghost" label="Attach a file" icon={<Plus />} disabled={busy} onClick={() => input.current?.click()} />}
    >
      <input
        ref={input}
        type="file"
        multiple
        hidden
        aria-label="Attach a file"
        onChange={async (event) => {
          const files = [...(event.target.files ?? [])]
          event.target.value = ''
          if (!files.length) return
          setBusy(true)
          await act(async () => {
            for (const file of files) await api.upload(task.id, file)
          })
          setBusy(false)
        }}
      />
      {!task.attachments.length && <p className="muted">Paste or drop files into the description or a comment, or attach them here.</p>}
      {images.length > 0 && (
        <div className="thumbs">
          {images.map((file) => (
            <div key={file.id} className="thumb">
              <button type="button" className="thumb-open" onClick={() => void open(file)} title={file.filename}>
                <Thumb id={file.id} name={file.filename} />
                <span className="thumb-name">{file.filename}</span>
              </button>
              <IconButton size="sm" variant="ghost" label={`Remove ${file.filename}`} icon={<X />} className="row-remove" onClick={() => void act(() => api.deleteAttachment(file.id))} />
            </div>
          ))}
        </div>
      )}
      {others.map((file) => (
        <div key={file.id} className="file">
          <button type="button" className="file-open" onClick={() => void open(file)}>
            <FileText aria-hidden />
            <span className="file-name">{file.filename}</span>
            <span className="file-size">{formatBytes(file.size)}</span>
          </button>
          <IconButton size="sm" variant="ghost" label={`Remove ${file.filename}`} icon={<X />} className="row-remove" onClick={() => void act(() => api.deleteAttachment(file.id))} />
        </div>
      ))}
    </Panel>
  )
}

function Thumb({ id, name }: { id: number; name: string }) {
  const [url, setUrl] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    attachmentBlob(id).then((blob) => live && setUrl(blob), () => {})
    return () => {
      live = false
    }
  }, [id])
  return url ? <img src={url} alt={name} /> : <span className="thumb-loading" />
}

/** Moves the task to a column of another board. */
function MoveDialog({ open, task, boards, onClose, onMove }: { open: boolean; task: TaskDetail; boards: Board[]; onClose: () => void; onMove: (column: number) => void }) {
  const others = boards.filter((b) => b.id !== task.board_id)
  const [board, setBoard] = useState<number | null>(null)
  const [columns, setColumns] = useState<Column[]>([])
  const [column, setColumn] = useState<number | null>(null)
  useEffect(() => {
    if (open) setBoard(others[0]?.id ?? null)
  }, [open]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (board === null) return
    let live = true
    api.board(board).then((view) => {
      if (!live) return
      setColumns(view.columns)
      setColumn(view.columns[0]?.id ?? null)
    })
    return () => {
      live = false
    }
  }, [board])
  return (
    <Modal
      open={open}
      onClose={onClose}
      icon={<ArrowRight />}
      title={`Move #${task.id} to another board`}
      description="It keeps its comments, files, subtasks and dependencies; its type becomes the board's type of the same name, else its default."
      actions={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={column === null} onClick={() => column !== null && onMove(column)}>
            Move
          </Button>
        </>
      }
    >
      {others.length ? (
        <div className="move-form">
          <label>
            <span>Board</span>
            <Select value={board ?? ''} onChange={(event) => setBoard(Number(event.target.value))}>
              {others.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.name}
                </option>
              ))}
            </Select>
          </label>
          <label>
            <span>Column</span>
            <Select value={column ?? ''} onChange={(event) => setColumn(Number(event.target.value))}>
              {columns.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </Select>
          </label>
        </div>
      ) : (
        <p>There's no other board yet.</p>
      )}
    </Modal>
  )
}
