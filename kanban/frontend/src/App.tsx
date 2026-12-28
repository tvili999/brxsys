import { MODAL_FRAME_NAME } from '@brxsys/client'
import { Banner, Button, cx, EmptyState, IconButton, Modal, Pill, useToast } from '@brxsys/ui-kit'
import { Activity, Ellipsis, FolderPlus, LockKeyhole, PanelLeft, Plus, Settings, SquareKanban, Trash2, Workflow } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useId, useRef, useState, useSyncExternalStore } from 'react'
import { ActivityPanel } from './ActivityPanel'
import { AutomationsPage } from './AutomationsPage'
import { api, watch, type BoardEvent, type BoardView as View, type TaskCard, type Tree } from './api'
import { BoardSettings, type Section } from './BoardSettings'
import { BoardView } from './BoardView'
import { KanbanSettings } from './KanbanSettings'
import { Menu, MenuItem } from './Menu'
import { session } from './session'
import { Sidebar, type Item } from './Sidebar'
import { reloadsTask } from './task/reloads'
import { TaskPage } from './task/TaskPage'

/**
 * Where the page is: `#/board/<id>`, `#/board/<id>/task/<id>`, or a board's automations,
 * `#/board/<id>/automations[/<column id>]`. The shell keeps it in its URL.
 */
type Route = { board: number | null; task: number | null; automations?: boolean; column?: number | null }

const parseRoute = (): Route => {
  const match = /^#\/board\/(\d+)(?:\/task\/(\d+)|\/(automations)(?:\/(\d+))?)?/.exec(window.location.hash)
  return {
    board: match ? Number(match[1]) : null,
    task: match?.[2] ? Number(match[2]) : null,
    automations: Boolean(match?.[3]),
    column: match?.[4] ? Number(match[4]) : null,
  }
}

const routeHash = (route: Route) => {
  if (route.board === null) return ''
  const board = `#/board/${route.board}`
  if (route.automations) return `${board}/automations${route.column ? `/${route.column}` : ''}`
  return route.task === null ? board : `${board}/task/${route.task}`
}

function useRoute() {
  const [route, setRoute] = useState(parseRoute)
  useEffect(() => {
    const onChange = () => setRoute(parseRoute())
    window.addEventListener('hashchange', onChange)
    return () => window.removeEventListener('hashchange', onChange)
  }, [])
  /** Goes to a board or task; `replace` doesn't add a history entry. */
  const navigate = useCallback((next: Route, replace = false) => {
    const hash = routeHash(next)
    if (hash !== window.location.hash) {
      const url = hash || window.location.pathname + window.location.search
      if (replace) history.replaceState(null, '', url)
      else history.pushState(null, '', url)
      setRoute(next)
    }
  }, [])
  return [route, navigate] as const
}

/** The board open last on the full page in this browser, opened again when the page opens without one. */
const LAST_BOARD_KEY = 'kanban.last-board'

/** Whether this page is shown in a shell modal (`openModal`), e.g. a task another package opens,
 * rather than as the kanban's own page: only the full page remembers and reopens the last board. */
const IN_MODAL = window.parent !== window && window.name.startsWith(MODAL_FRAME_NAME)

function readLastBoard(): number | null {
  try {
    const text = localStorage.getItem(LAST_BOARD_KEY)
    const id = Number(text)
    return text && Number.isInteger(id) && id > 0 ? id : null
  } catch {
    return null
  }
}

function writeLastBoard(id: number | null) {
  try {
    if (id === null) localStorage.removeItem(LAST_BOARD_KEY)
    else localStorage.setItem(LAST_BOARD_KEY, String(id))
  } catch {
    // Only remembered for this visit.
  }
}

const COLLAPSED_KEY = 'kanban.collapsed'
/** Under the kit's tablet breakpoint the sidebar is a drawer (see index.css). */
const DRAWER_MEDIA = '(width < 960px)'

export default function App() {
  const sessionState = useSyncExternalStore(session.subscribe, session.getState)
  const me = sessionState.status === 'ready' ? sessionState.grant.user.username : null
  const toast = useToast()
  const [route, navigate] = useRoute()
  const [tree, setTree] = useState<Tree | null>(null)
  const [view, setView] = useState<View | null>(null)
  const [events, setEvents] = useState<BoardEvent[]>([])
  const [error, setError] = useState<string | null>(null)
  const [live, setLive] = useState(false)
  const [showActivity, setShowActivity] = useState(false)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [settingsSection, setSettingsSection] = useState<Section>('general')
  const [adding, setAdding] = useState<number | null>(null)
  const [taskVersion, setTaskVersion] = useState(0)
  const [kanbanSettingsOpen, setKanbanSettingsOpen] = useState(false)
  const [settingsVersion, setSettingsVersion] = useState(0)
  const [pipelineVersion, setPipelineVersion] = useState(0)
  const [deleting, setDeleting] = useState<{ id: number; name: string } | null>(null)
  const [collapsed, setCollapsed] = useState<Set<number>>(() => {
    try {
      return new Set(JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? '[]') as number[])
    } catch {
      return new Set()
    }
  })

  const [drawerOpen, setDrawerOpen] = useState(false)
  /** Whether the open drawer has a history entry of its own, which the browser's Back removes. */
  const drawerEntry = useRef(false)
  /** What to do once the drawer's entry is gone, e.g. open the board picked in it. */
  const afterDrawer = useRef<(() => void) | null>(null)
  /** Back was asked for and hasn't happened yet: asking again (a double tap) would leave the page. */
  const drawerClosing = useRef(false)
  const drawerButton = useRef<HTMLButtonElement>(null)
  const drawerId = useId()

  const openDrawer = () => {
    if (drawerEntry.current) return
    // An entry of its own, so the Back button closes the drawer rather than leaving the board.
    history.pushState(history.state, '', location.href)
    drawerEntry.current = true
    setDrawerOpen(true)
  }

  /** Closes the drawer, then runs `then`. With its history entry, that's once Back has removed it:
   * navigating before would change the entry that's going away. */
  const closeDrawer = useCallback((then?: () => void) => {
    if (drawerEntry.current) {
      afterDrawer.current = then ?? null
      if (!drawerClosing.current) {
        drawerClosing.current = true
        history.back()
      }
      return
    }
    setDrawerOpen(false)
    then?.()
  }, [])

  useEffect(() => {
    const onPopState = () => {
      if (!drawerEntry.current) return
      drawerEntry.current = false
      drawerClosing.current = false
      setDrawerOpen(false)
      // The delete confirmation opened from the drawer's menu goes with it, like the tree's own menus.
      setDeleting(null)
      const then = afterDrawer.current
      afterDrawer.current = null
      then?.()
    }
    window.addEventListener('popstate', onPopState)
    return () => window.removeEventListener('popstate', onPopState)
  }, [])

  useEffect(() => {
    if (!drawerOpen) return
    document.getElementById(drawerId)?.focus()
    // Escape closes it, unless it's for a field or a dialog in it (renaming, a menu).
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.defaultPrevented) return
      if (event.target instanceof Element && event.target.closest('input, textarea, dialog')) return
      closeDrawer(() => drawerButton.current?.focus())
    }
    // A frame grown past the breakpoint shows the sidebar beside the board instead.
    const media = window.matchMedia(DRAWER_MEDIA)
    const onMedia = () => !media.matches && closeDrawer()
    document.addEventListener('keydown', onKeyDown)
    media.addEventListener('change', onMedia)
    return () => {
      document.removeEventListener('keydown', onKeyDown)
      media.removeEventListener('change', onMedia)
    }
  }, [drawerOpen, drawerId, closeDrawer])

  const fail = useCallback(
    (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) }),
    [toast],
  )

  const loadTree = useCallback(async () => {
    try {
      setTree(await api.tree())
      setError(null)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }, [])

  // Loads are numbered so a slow, older answer can't overwrite a newer one.
  const loads = useRef(0)
  const boardRef = useRef(route.board)
  boardRef.current = route.board
  const taskRef = useRef(route.task)
  taskRef.current = route.task
  // For loads to leave a board that's gone; navigate is stable, the ref just saves an argument.
  const navigateRef = useRef(navigate)
  navigateRef.current = navigate
  const loadBoard = useCallback(async () => {
    const board = boardRef.current
    const load = ++loads.current
    if (board === null) {
      setView(null)
      return
    }
    try {
      const [loaded, recent] = await Promise.all([api.board(board), api.events(board)])
      if (load !== loads.current) return
      setView(loaded)
      setEvents(recent)
      setError(null)
    } catch (err) {
      if (load !== loads.current) return
      setView(null)
      const message = err instanceof Error ? err.message : String(err)
      // Deleted, here or elsewhere: go to another board rather than show an error.
      if (message === 'not found') navigateRef.current({ board: null, task: null }, true)
      else setError(message)
    }
  }, [])

  useEffect(() => {
    void loadBoard()
    setAdding(null)
  }, [route.board, loadBoard])

  // The board open last time, when the page opens without one in the URL (a link's board wins). Read
  // once: later on, a board that's gone gives way to the first one.
  const [startBoard] = useState(() => (route.board === null && !IN_MODAL ? readLastBoard() : null))
  const lastBoard = useRef(startBoard)

  // When none is chosen, the one open last time if the tree still has it (checked there, so one
  // that's gone never shows a "not found"), else the first board. Replacing the URL adds no history entry, so Back still
  // leaves the page.
  useEffect(() => {
    if (route.board !== null || !tree) return
    const last = lastBoard.current
    lastBoard.current = null
    const next = tree.boards.find((b) => b.id === last) ?? tree.boards[0]
    if (next) navigate({ board: next.id, task: null }, true)
    // Gone, or no boards left: forgotten, so it isn't tried again.
    else if (!IN_MODAL) writeLastBoard(null)
  }, [route.board, tree, navigate])

  // The open board is opened again next time, also one from a link. Not in a modal: a task shown
  // there isn't the user's open board.
  useEffect(() => {
    if (route.board !== null && !IN_MODAL) writeLastBoard(route.board)
  }, [route.board])

  // Everyone's changes come back as events: reload what they touch.
  const anonymous = sessionState.status === 'anonymous'
  useEffect(() => {
    if (anonymous) return
    const abort = new AbortController()
    void watch(
      (message) => {
        if (message.type !== 'event') {
          void loadTree()
          void loadBoard()
          setTaskVersion((v) => v + 1)
          setSettingsVersion((v) => v + 1)
          setPipelineVersion((v) => v + 1)
          return
        }
        const { kind, board_id } = message.event
        if (/^(folder|board)\./.test(kind)) void loadTree()
        if (board_id !== null && board_id === boardRef.current) {
          // Gone: move on without asking for it.
          if (kind === 'board.deleted') navigateRef.current({ board: null, task: null }, true)
          else void loadBoard()
        }
        if (reloadsTask(message.event, taskRef.current)) setTaskVersion((v) => v + 1)
        if (kind.startsWith('settings.')) setSettingsVersion((v) => v + 1)
        // Columns come and go with their pipelines.
        if (/^(pipeline|column)\./.test(kind) && board_id === boardRef.current) setPipelineVersion((v) => v + 1)
      },
      setLive,
      abort.signal,
    )
    return () => abort.abort()
  }, [anonymous, loadTree, loadBoard])

  const run = async (change: () => Promise<unknown>) => {
    try {
      await change()
      return true
    } catch (err) {
      fail(err)
      return false
    }
  }

  /** Moves the task on the page right away, then on the server. */
  const move = (task: TaskCard, columnId: number, index: number) => {
    setView((current) => current && { ...current, tasks: moveLocally(current.tasks, task.id, columnId, index) })
    api.moveTask(task.id, columnId, index).catch((err) => {
      fail(err)
      void loadBoard()
    })
  }

  if (anonymous) {
    return (
      <main className="page-message">
        <EmptyState
          icon={<LockKeyhole />}
          title="Open the boards in brxsys"
          description="The boards need to know who you are, which the system tells them when they're opened as one of its pages."
        />
      </main>
    )
  }

  const board = view?.board.id === route.board ? view : null
  const openBoardSettings = () => {
    setSettingsSection('general')
    setSettingsOpen(true)
  }
  const toggle = (folder: number) =>
    setCollapsed((current) => {
      const next = new Set(current)
      if (!next.delete(folder)) next.add(folder)
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next]))
      return next
    })

  /** On narrow frames only: opens the boards drawer. */
  const drawerToggle = (
    <IconButton
      ref={drawerButton}
      className="drawer-button"
      label="Boards"
      icon={<PanelLeft />}
      aria-expanded={drawerOpen}
      aria-controls={drawerId}
      onClick={openDrawer}
    />
  )

  return (
    <div className="app">
      <Sidebar
        id={drawerId}
        className={cx(drawerOpen && 'kb-sidebar--open')}
        drawerOpen={drawerOpen}
        folders={tree?.folders ?? []}
        boards={tree?.boards ?? []}
        selected={route.board}
        collapsed={collapsed}
        onToggle={toggle}
        onSelect={(id) => closeDrawer(() => navigate({ board: id, task: null }))}
        onCreateFolder={(name, parent) => void run(() => api.createFolder(name, parent)).then(() => loadTree())}
        onCreateBoard={async (name, folder) => {
          try {
            const created = await api.createBoard(name, folder)
            await loadTree()
            closeDrawer(() => navigate({ board: created.id, task: null }))
          } catch (err) {
            fail(err)
          }
        }}
        onRename={(item: Item, name) =>
          void run(() => (item.kind === 'folder' ? api.updateFolder(item.id, { name }) : api.updateBoard(item.id, { name }))).then(() =>
            loadTree(),
          )
        }
        onDelete={(item) => {
          if (item.kind === 'folder') void run(() => api.deleteFolder(item.id)).then(() => loadTree())
          else setDeleting({ id: item.id, name: tree?.boards.find((b) => b.id === item.id)?.name ?? 'the board' })
        }}
        onMove={(item, folder) =>
          void run(() =>
            item.kind === 'folder' ? api.updateFolder(item.id, { parent_id: folder }) : api.updateBoard(item.id, { folder_id: folder }),
          ).then(() => loadTree())
        }
        onOpenSettings={() => setKanbanSettingsOpen(true)}
      />
      {drawerOpen && <div className="drawer-backdrop" aria-hidden onClick={() => closeDrawer()} />}

      <main className="main">
        {error && (
          <Banner
            title="Something went wrong"
            actions={
              <Button size="sm" onClick={() => void Promise.all([loadTree(), loadBoard()])}>
                Retry
              </Button>
            }
          >
            {error}
          </Banner>
        )}
        {route.automations && board ? (
          <AutomationsPage
            board={board}
            columnId={route.column ?? null}
            version={pipelineVersion}
            onColumn={(column) => navigate({ board: board.board.id, task: null, automations: true, column }, true)}
            onBack={() => navigate({ board: board.board.id, task: null })}
          />
        ) : route.task !== null ? (
          <TaskPage
            taskId={route.task}
            boards={tree?.boards ?? []}
            me={me}
            live={live}
            version={taskVersion}
            onBack={(boardId) => navigate({ board: boardId, task: null })}
            onOpen={(task) => navigate({ board: route.board, task })}
            onBoard={(boardId, task) => boardId !== route.board && navigate({ board: boardId, task }, true)}
            onDeleted={(boardId) => navigate({ board: boardId, task: null })}
          />
        ) : board ? (
          <>
            <header className="board-header">
              {drawerToggle}
              <span className={`board-tile board-tile--large bx-tone-${board.board.color}`}>
                <SquareKanban aria-hidden />
              </span>
              <div className="board-heading">
                <h1>{board.board.name}</h1>
                {board.board.description && <p>{board.board.description}</p>}
              </div>
              <div className="board-actions">
                <Pill tone={live ? 'green' : 'neutral'} dot title={live ? 'Changes show up live' : 'Reconnecting'}>
                  {live ? 'Live' : 'Offline'}
                </Pill>
                {/* On phones these three go into the "⋯" menu at the end. */}
                <Button
                  className="board-action-wide"
                  variant={showActivity ? 'soft' : 'default'}
                  icon={<Activity />}
                  aria-pressed={showActivity}
                  onClick={() => setShowActivity((shown) => !shown)}
                >
                  Activity
                </Button>
                <Button
                  className="board-action-wide"
                  icon={<Workflow />}
                  onClick={() => navigate({ board: board.board.id, task: null, automations: true })}
                >
                  Automations
                </Button>
                <IconButton className="board-action-wide" label="Board settings" icon={<Settings />} onClick={openBoardSettings} />
                <Button variant="primary" icon={<Plus />} onClick={() => setAdding(board.columns[0]?.id ?? null)}>
                  New task
                </Button>
                <div className="board-more">
                  <Menu label="Board actions" button={<Ellipsis aria-hidden />} buttonClassName="icon-round">
                    {(close) => (
                      <>
                        <MenuItem
                          role="menuitemcheckbox"
                          selected={showActivity}
                          lead={<Activity aria-hidden />}
                          onClick={() => (close(), setShowActivity((shown) => !shown))}
                        >
                          Activity
                        </MenuItem>
                        <MenuItem
                          role="menuitem"
                          aria-checked={undefined}
                          lead={<Workflow aria-hidden />}
                          onClick={() => (close(), navigate({ board: board.board.id, task: null, automations: true }))}
                        >
                          Automations
                        </MenuItem>
                        <MenuItem role="menuitem" aria-checked={undefined} lead={<Settings aria-hidden />} onClick={() => (close(), openBoardSettings())}>
                          Board settings
                        </MenuItem>
                      </>
                    )}
                  </Menu>
                </div>
              </div>
            </header>
            <div className="workspace">
              <BoardView
                key={board.board.id}
                boardId={board.board.id}
                columns={board.columns}
                tasks={board.tasks}
                onMove={move}
                onOpen={(task) => navigate({ board: board.board.id, task: task.id })}
                onCreate={(columnId, title) =>
                  run(() => api.createTask({ board_id: board.board.id, column_id: columnId, title })).then(() => loadBoard())
                }
                adding={adding}
                setAdding={setAdding}
              />
              {showActivity && <ActivityPanel events={events} />}
            </div>
            <BoardSettings
              open={settingsOpen}
              section={settingsSection}
              onSection={setSettingsSection}
              board={board.board}
              columns={board.columns}
              types={board.types}
              folders={tree?.folders ?? []}
              onClose={() => setSettingsOpen(false)}
              onChanged={() => void Promise.all([loadTree(), loadBoard()])}
              onDeleted={() => {
                setSettingsOpen(false)
                navigate({ board: null, task: null })
                void loadTree()
              }}
            />
          </>
        ) : (
          tree &&
          !tree.boards.length && (
            <>
              {/* The sidebar, where boards are made, is a drawer on narrow frames. */}
              <header className="board-header board-header--empty">{drawerToggle}</header>
              <EmptyState
                className="page-message"
                icon={<FolderPlus />}
                title="No boards yet"
                description="Make a folder for each project in the sidebar, then add boards to it: each board has its own columns."
              />
            </>
          )
        )}
      </main>

      <KanbanSettings open={kanbanSettingsOpen} version={settingsVersion} onClose={() => setKanbanSettingsOpen(false)} />

      <Modal
        open={deleting !== null}
        onClose={() => setDeleting(null)}
        icon={<Trash2 />}
        tone="rose"
        title={`Delete “${deleting?.name}”?`}
        description="Its columns, task types, tasks, comments and files are deleted too. Subtasks on other boards stay."
        actions={
          <>
            <Button variant="ghost" onClick={() => setDeleting(null)}>
              Keep it
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                const target = deleting
                setDeleting(null)
                if (!target) return
                void run(() => api.deleteBoard(target.id)).then((ok) => {
                  if (!ok) return
                  if (route.board === target.id) navigate({ board: null, task: null })
                  void loadTree()
                })
              }}
            >
              Delete board
            </Button>
          </>
        }
      />
    </div>
  )
}

/** The tasks with one moved to `index` in a column, as the server will have them. */
function moveLocally(tasks: TaskCard[], taskId: number, columnId: number, index: number): TaskCard[] {
  const task = tasks.find((t) => t.id === taskId)
  if (!task) return tasks
  const target = tasks.filter((t) => t.column_id === columnId && t.id !== taskId).sort((a, b) => a.position - b.position)
  target.splice(Math.min(index, target.length), 0, { ...task, column_id: columnId })
  const positions = new Map(target.map((t, position) => [t.id, position]))
  if (task.column_id !== columnId) {
    tasks
      .filter((t) => t.column_id === task.column_id && t.id !== taskId)
      .sort((a, b) => a.position - b.position)
      .forEach((t, position) => positions.set(t.id, position))
  }
  return tasks.map((t) =>
    t.id === taskId
      ? { ...t, column_id: columnId, position: positions.get(taskId)! }
      : positions.has(t.id)
        ? { ...t, position: positions.get(t.id)! }
        : t,
  )
}
