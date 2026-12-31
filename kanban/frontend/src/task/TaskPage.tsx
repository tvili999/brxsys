import { Button, cx } from '@brxsys/ui-kit'
import { Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import type { Board } from '../api'
import { isViewTab, type Tab } from '../route'
import type { TaskViews } from '../useTaskViews'
import { DeleteDialog } from './DeleteDialog'
import { DependenciesPanel } from './DependenciesPanel'
import { Description } from './Description'
import { DetailsPanel } from './DetailsPanel'
import { FilesPanel } from './FilesPanel'
import { Header } from './Header'
import { MetadataPanel } from './MetadataPanel'
import { MoveDialog } from './MoveDialog'
import { FlagNotice, WaitingNotice } from './Notices'
import { PipelinePanel } from './PipelinePanel'
import type { Picked } from './shown'
import { Subtasks } from './Subtasks'
import { TaskTabs } from './TaskTabs'
import { TopBar } from './TopBar'
import { useColumnPipeline } from './useColumnPipeline'
import { useKeptScroll } from './useKeptScroll'
import { useLinks } from './useLinks'
import { useTask, type LoadedTask } from './useTask'
import { tabOf, viewsFor } from './views'

type Props = {
  taskId: number
  /** Every board, for moving the task to another. */
  boards: Board[]
  me: string | null
  live: boolean
  /** Bumped when something may have changed it, to reload. */
  version: number
  /** Bumped when its board's pipelines may have changed. */
  pipelineVersion: number
  /** The tabs other packages add to tasks. */
  views: TaskViews
  tab: Tab
  onTab: (tab: Tab) => void
  /** The run and step picked in the Execution tab. */
  picked: Picked
  onPick: (picked: Picked) => void
  onBack: (board: number) => void
  onOpen: (task: number) => void
  /** The task is on another board than the page's: go there. */
  onBoard: (board: number, task: number) => void
  onDeleted: (board: number) => void
  /** To a column's pipeline in the board's automations. */
  onPipeline: (board: number, column: number) => void
}

/** A task as a page: header, description, subtasks and tabs, and a rail of its details. */
export function TaskPage({ taskId, version, onBoard, ...rest }: Props) {
  const page = useTask({ taskId, version, onBoard })
  const { task } = page

  useEffect(() => {
    window.scrollTo?.(0, 0)
  }, [taskId])

  // Another task's runs mustn't be taken for this one's. A link to a package's tab waits a moment for
  // it, rather than showing Comments first.
  if (task?.id !== taskId || (rest.views.waiting && isViewTab(rest.tab))) return <div className="task-page task-page--loading" aria-busy="true" />
  return <LoadedPage page={{ ...page, task }} {...rest} />
}

type LoadedProps = Omit<Props, 'taskId' | 'version' | 'onBoard'> & {
  page: LoadedTask
}

/** The page of a loaded task. Opening another one removes it, with the drafts in it. */
function LoadedPage({ page, boards, me, live, views: { views: known }, tab: wanted, onTab, picked, onPick, onBack, onOpen, onDeleted, pipelineVersion, onPipeline }: LoadedProps) {
  const { task } = page
  const links = useLinks(page)
  const pipeline = useColumnPipeline(task, pipelineVersion)
  const [dialog, setDialog] = useState<'move' | 'delete' | null>(null)
  const board = boards.find((b) => b.id === task.board_id)
  const views = viewsFor(known ?? [], task.metadata)
  const view = views.find((of) => tabOf(of) === wanted)
  // A tab that isn't there (its metadata was removed, or its package) gives way to the first one.
  const gone = isViewTab(wanted) && !view
  const tab = gone ? 'comments' : wanted
  useEffect(() => {
    if (gone && known) onTab('comments')
  })
  const wide = view?.wide ?? false
  const scroll = useKeptScroll(wide)

  return (
    <div className={cx('task-page', wide && 'task-page--wide')} {...scroll}>
      <TopBar page={page} live={live} titled={wide} onBack={() => onBack(task.board_id)} onMove={() => setDialog('move')} onDelete={() => setDialog('delete')} />
      <Header page={page} onOpen={onOpen} />

      <div className="task-columns">
        <div className="task-main">
          {task.flag && <FlagNotice flag={task.flag} onClear={() => void page.clearFlag()} />}
          <WaitingNotice dependencies={task.depends_on} onOpen={onOpen} />
          <Description page={page} />
          <Subtasks task={task} links={links} onOpen={onOpen} />
          <TaskTabs page={page} runnable={pipeline !== null} me={me} views={views} tab={tab} onTab={onTab} picked={picked} onPick={onPick} />
        </div>

        <aside className="task-rail" aria-label="Details">
          <DetailsPanel page={page} links={links} board={board?.name ?? task.board_name} onOpen={onOpen} onMove={() => setDialog('move')} />
          <DependenciesPanel task={task} links={links} onOpen={onOpen} />
          <MetadataPanel page={page} />
          <PipelinePanel task={task} pipeline={pipeline} onEdit={() => onPipeline(task.board_id, task.column_id)} />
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
