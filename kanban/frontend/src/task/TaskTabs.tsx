import { Button, cx } from '@brxsys/ui-kit'
import { Activity, ArrowDown, ArrowUp, MessageSquare, Workflow } from '@brxsys/ui-kit/icons'
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import type { PackageView } from '../api'
import { isViewTab, TABS, type Tab, type ViewTab } from '../route'
import { ActivityList } from './ActivityList'
import { CommentList } from './Comments'
import { Execution } from './Execution'
import { RunButton } from './RunButton'
import { scrollIntoRow } from './scrollIntoRow'
import type { Picked } from './shown'
import { runDot, tabForKey } from './tabs'
import { useActivity } from './useActivity'
import { useCommentOrder } from './useCommentOrder'
import { useComments } from './useComments'
import type { LoadedTask } from './useTask'
import { ViewFrame } from './ViewFrame'
import { viewIcon } from './viewIcons'
import { tabOf, withOpen } from './views'

const LOOKS = {
  comments: { name: 'Comments', Icon: MessageSquare },
  activity: { name: 'Activity', Icon: Activity },
  execution: { name: 'Execution', Icon: Workflow },
}

type Props = {
  page: LoadedTask
  /** Whether the task's column has a pipeline. */
  runnable: boolean
  me: string | null
  /** The other packages' pages this task has as tabs, after its own. */
  views: PackageView[]
  tab: Tab
  onTab: (tab: Tab) => void
  /** The run and step picked in the Execution tab. */
  picked: Picked
  onPick: (picked: Picked) => void
}

/** The task's conversation, its history and its automation runs as tabs, and other packages' pages. */
export function TaskTabs({ page, runnable, me, views, tab, onTab, picked, onPick }: Props) {
  const id = useId()
  const buttons = useRef<Partial<Record<Tab, HTMLButtonElement | null>>>({})
  const comments = useComments(page)
  const [order, toggleOrder] = useCommentOrder()
  const activity = useActivity(page, me, tab === 'activity')
  const dot = runDot(page.runs)
  const counts: Partial<Record<Tab, ReactNode>> = { comments: page.task.comments.length, activity: activity.count('all') }

  const looks = [
    ...TABS.map((of) => ({ of: of as Tab, ...LOOKS[of] })),
    ...views.map((view) => ({ of: tabOf(view) as Tab, name: view.title, Icon: viewIcon(view.icon) })),
  ]
  const tabs = looks.map(({ of }) => of)
  const [loaded, setLoaded] = useState<ViewTab[]>([])
  const opened = withOpen(loaded, views.map(tabOf), tab)
  if (opened !== loaded) setLoaded(opened)

  // With more tabs than fit, the open one may be off to the side.
  const count = tabs.length
  useEffect(() => {
    const button = buttons.current[tab]
    if (button?.parentElement) scrollIntoRow(button.parentElement, button)
  }, [tab, count])

  const onKeyDown = (event: KeyboardEvent) => {
    // With a modifier it's the browser's, e.g. Alt+← goes back.
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return
    const next = tabForKey(tabs, tab, event.key)
    if (!next) return
    event.preventDefault()
    if (next !== tab) onTab(next)
    buttons.current[next]?.focus()
  }

  const panel = (of: Tab) => ({
    id: `${id}-${of}-panel`,
    className: 'task-tabpanel',
    role: 'tabpanel',
    'aria-labelledby': `${id}-${of}`,
    tabIndex: 0,
    hidden: tab !== of,
  })

  return (
    <div className="task-tabs">
      <div className="task-tabs-bar">
        <div className="task-tablist" role="tablist" aria-label="Task sections" onKeyDown={onKeyDown}>
          {looks.map(({ of, name, Icon }) => (
            <button
              key={of}
              ref={(button) => {
                buttons.current[of] = button
              }}
              type="button"
              role="tab"
              id={`${id}-${of}`}
              className="task-tab"
              aria-selected={tab === of}
              // A package's page isn't there before it's opened.
              aria-controls={!isViewTab(of) || opened.includes(of) ? `${id}-${of}-panel` : undefined}
              tabIndex={tab === of ? 0 : -1}
              // The open one again would lose the run and step picked in it.
              onClick={() => of !== tab && onTab(of)}
            >
              <span className="task-tab-icon" aria-hidden>
                <Icon />
              </span>
              <span className="task-tab-name">{name}</span>
              {counts[of] !== undefined && <span className="task-tab-count">{counts[of]}</span>}
              {of === 'execution' && dot && (
                <>
                  <span className={cx('task-tab-dot', `bx-tone-${dot.tone}`)} title={`The latest run: ${dot.label}`} aria-hidden />
                  <span className="bx-visually-hidden">{dot.label}</span>
                </>
              )}
            </button>
          ))}
        </div>
        {tab === 'comments' && (
          <Button
            size="sm"
            variant="ghost"
            className="task-tabs-action"
            icon={order === 'oldest' ? <ArrowDown /> : <ArrowUp />}
            title={order === 'oldest' ? 'Show the newest first' : 'Show the oldest first'}
            onClick={toggleOrder}
          >
            {order === 'oldest' ? 'Oldest first' : 'Newest first'}
          </Button>
        )}
        {tab === 'execution' && (
          <RunButton
            task={page.task}
            runs={page.runs}
            runnable={runnable}
            onRun={page.runAgain}
            onStop={(run) => void page.stopRun(run)}
            onAnswer={(started) => {
              // The button that had the focus is gone.
              buttons.current.execution?.focus()
              // The newest run is the one that just started.
              if (started) onPick({ run: null, step: null })
            }}
          />
        )}
      </div>
      {/* Stays while it's hidden, so what's being written in it, or uploaded, isn't lost. */}
      <div {...panel('comments')}>
        <CommentList page={page} comments={comments} me={me} order={order} />
      </div>
      <div {...panel('activity')}>
        {tab === 'activity' && (
          <ActivityList
            activity={activity}
            onPick={(pick) => {
              // The link goes with the list, which may be scrolled far down.
              buttons.current.execution?.focus()
              onPick(pick)
            }}
          />
        )}
      </div>
      <div {...panel('execution')}>
        {tab === 'execution' && <Execution runs={page.runs} me={me} picked={picked} onPick={onPick} />}
      </div>
      {/* Loaded once they're opened, and kept from then on. */}
      {opened.map((of) => (
        <div key={of} {...panel(of)} className="task-tabpanel task-tabpanel--view" tabIndex={undefined}>
          <ViewFrame view={views.find((view) => tabOf(view) === of)!} task={page.task} />
        </div>
      ))}
    </div>
  )
}
