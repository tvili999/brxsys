import { Button, formatTimeAgo, IconButton } from '@brxsys/ui-kit'
import { ArrowRight, Check, CornerLeftUp, X } from '@brxsys/ui-kit/icons'
import { Menu, MenuItem } from '../Menu'
import { TaskPicker } from '../TaskPicker'
import { lookOf, TypeIcon } from '../taskTypes'
import { columnColor } from './columnColor'
import { ChevronMark, Panel, ParentChip, Prop } from './parts'
import { subtaskProgress } from './progress'
import type { Links } from './useLinks'
import type { LoadedTask } from './useTask'

type Props = {
  page: LoadedTask
  links: Links
  /** The name of the task's board. */
  board: string
  onOpen: (task: number) => void
  /** Move the task to another board. */
  onMove: () => void
}

/** The rail's main panel: status, type and parent, which can be changed, and facts about the task. */
export function DetailsPanel({ page, links, board, onOpen, onMove }: Props) {
  const { task } = page
  const { done, total } = subtaskProgress(task.subtasks)
  return (
    <Panel title="Details" className="rail-panel--details">
      <Prop label="Status">
        <StatusMenu page={page} onMove={onMove} />
      </Prop>
      <Prop label="Type">
        <TypeMenu page={page} />
      </Prop>
      <Prop label="Parent">
        {task.parent ? (
          <span className="parent-value">
            <ParentChip parent={task.parent} onOpen={onOpen}>
              <span>{task.parent.title}</span>
            </ParentChip>
            <IconButton size="sm" variant="ghost" label="Detach from the parent" icon={<X />} onClick={links.detachParent} />
          </span>
        ) : (
          <Button size="sm" variant="ghost" icon={<CornerLeftUp />} onClick={() => links.pick('parent')}>
            Set parent
          </Button>
        )}
      </Prop>
      {links.picking === 'parent' && (
        <TaskPicker
          label="Find the parent task"
          exclude={[task.id, ...task.subtasks.map((s) => s.id)]}
          onCancel={links.cancelPicking}
          onPick={links.link}
        />
      )}
      {total > 0 && (
        <Prop label="Progress">
          <span className="progress-value">
            <span className="mini-bar">
              <span style={{ width: `${(done / total) * 100}%` }} />
            </span>
            {done} / {total}
          </span>
        </Prop>
      )}
      {/* Under the header's line that says the same, so narrow screens leave them out. */}
      <div className="rail-divider rail-meta" />
      <Prop label="Board" className="rail-meta">
        {board}
      </Prop>
      <Prop label="Created" className="rail-meta">
        {task.created_by} · {formatTimeAgo(task.created_at)}
      </Prop>
      <Prop label="Updated" className="rail-meta">
        {formatTimeAgo(task.updated_at)}
      </Prop>
    </Panel>
  )
}

function StatusMenu({ page: { task, columns, moveTo }, onMove }: Pick<Props, 'page' | 'onMove'>) {
  const column = columns.find((c) => c.id === task.column_id)
  return (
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
                if (c.id !== task.column_id) void moveTo(c.id)
              }}
            >
              {c.name}
            </MenuItem>
          ))}
          <div className="menu-divider" />
          <MenuItem lead={<ArrowRight aria-hidden />} onClick={() => (close(), onMove())}>
            Move to another board…
          </MenuItem>
        </>
      )}
    </Menu>
  )
}

function TypeMenu({ page: { task, setType } }: Pick<Props, 'page'>) {
  return (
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
              if (t.id !== task.type_id) void setType(t.id)
            }}
          >
            {t.name}
          </MenuItem>
        ))
      }
    </Menu>
  )
}
