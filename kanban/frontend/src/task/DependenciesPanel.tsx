import { cx, IconButton } from '@brxsys/ui-kit'
import { Plus, X } from '@brxsys/ui-kit/icons'
import type { TaskDetail, TaskRef } from '../api'
import { TaskPicker } from '../TaskPicker'
import { lookOf, TypeIcon } from '../taskTypes'
import { Panel } from './parts'
import type { Links } from './useLinks'

/** The tasks it waits on, and those that wait on it. */
export function DependenciesPanel({ task, links, onOpen }: { task: TaskDetail; links: Links; onOpen: (task: number) => void }) {
  return (
    <Panel
      title="Dependencies"
      className="rail-panel--dependencies"
      action={<IconButton size="sm" variant="ghost" label="Add a dependency" icon={<Plus />} onClick={() => links.pick('dependency')} />}
    >
      {links.picking === 'dependency' && (
        <TaskPicker
          label="Find a task it waits on"
          exclude={[task.id, ...task.depends_on.map((d) => d.id)]}
          onCancel={links.cancelPicking}
          onPick={links.link}
        />
      )}
      {!task.depends_on.length && !task.blocks.length && links.picking !== 'dependency' && (
        <p className="muted">Waits on nothing, blocks nothing.</p>
      )}
      {task.depends_on.length > 0 && (
        <>
          <span className="rail-label">Waits on</span>
          {task.depends_on.map((dep) => (
            <DependencyRow key={dep.id} task={dep} onOpen={onOpen} onRemove={() => links.removeDependency(dep.id)} />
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
