import { Button } from '@brxsys/ui-kit'
import { Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import type { Board } from '../api'
import { Activity } from './Activity'
import { DeleteDialog } from './DeleteDialog'
import { DependenciesPanel } from './DependenciesPanel'
import { Description } from './Description'
import { DetailsPanel } from './DetailsPanel'
import { FilesPanel } from './FilesPanel'
import { Header } from './Header'
import { MoveDialog } from './MoveDialog'
import { FlagNotice, WaitingNotice } from './Notices'
import { Runs } from './Runs'
import { Subtasks } from './Subtasks'
import type { Filter } from './timeline'
import { TopBar } from './TopBar'
import { useLinks } from './useLinks'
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
  const { task } = page
  const links = useLinks(page)
  const [dialog, setDialog] = useState<'move' | 'delete' | null>(null)
  const board = boards.find((b) => b.id === task.board_id)

  return (
    <div className="task-page">
      <TopBar page={page} live={live} onBack={() => onBack(task.board_id)} onMove={() => setDialog('move')} onDelete={() => setDialog('delete')} />
      <Header page={page} onOpen={onOpen} />

      <div className="task-columns">
        <div className="task-main">
          {task.flag && <FlagNotice flag={task.flag} onClear={() => void page.clearFlag()} />}
          <WaitingNotice dependencies={task.depends_on} onOpen={onOpen} />
          <Description page={page} />
          <Subtasks task={task} links={links} onOpen={onOpen} />
          <Runs runs={page.runs} onStop={(run) => void page.stopRun(run)} />
          <Activity page={page} me={me} filter={filter} setFilter={setFilter} />
        </div>

        <aside className="task-rail" aria-label="Details">
          <DetailsPanel page={page} links={links} board={board?.name ?? task.board_name} onOpen={onOpen} onMove={() => setDialog('move')} />
          <DependenciesPanel task={task} links={links} onOpen={onOpen} />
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
