import { Banner, Button, EmptyState, IconButton, useBackToClose, useToast } from '@brxsys/ui-kit'
import { BookOpen, LockKeyhole, PanelLeft, Plus } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { api, watch } from './api'
import { commentsChanged } from './comments/threads'
import { DeletedPages } from './DeletedPages'
import { anyUnsaved, flushDrafts, getDraft, getStuck, openDraft, refreshUnsaved, resumeDrafts, subscribeStuck } from './drafts'
import { isSearchKey } from './keys'
import { headingOf, routeHash, routeOf, type Route } from './links'
import { NARROW_MEDIA } from './media'
import { MoveDialog } from './MoveDialog'
import { PageView } from './PageView'
import { SearchWindow } from './SearchWindow'
import { session } from './session'
import { Sidebar } from './Sidebar'
import { Tree, type Place } from './tree'
import { Wiki } from './wiki'

/** The heading the URL names, if any: an object, as going to the same one again is another visit. */
function targetOf(hash: string) {
  const heading = headingOf(hash)
  return heading === null ? null : { heading }
}

/** What the URL names, e.g. `#/page/<id>`. The shell keeps it in its own URL. */
function useRoute() {
  const [route, setRoute] = useState(() => routeOf(window.location.hash))
  const [target, setTarget] = useState(() => targetOf(window.location.hash))
  useEffect(() => {
    const onChange = () => {
      setRoute(routeOf(window.location.hash))
      setTarget(targetOf(window.location.hash))
    }
    window.addEventListener('hashchange', onChange)
    return () => window.removeEventListener('hashchange', onChange)
  }, [])
  /** `replace` doesn't add a history entry. */
  const navigate = useCallback((next: Route, replace = false, heading: string | null = null) => {
    const url = next === null ? window.location.pathname + window.location.search : routeHash(next, heading)
    if (replace) history.replaceState(null, '', url)
    else if (url !== window.location.hash) history.pushState(null, '', url)
    setRoute(next)
    setTarget(heading === null ? null : { heading })
  }, [])
  return [route, target, navigate] as const
}

function read<T>(key: string, fallback: T): T {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? 'null') as T | null) ?? fallback
  } catch {
    return fallback
  }
}

function write(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value))
  } catch {
    // Only remembered for this visit.
  }
}

/** The pages whose subpages are shown in the tree, and the page open last, in this browser. */
const OPEN_KEY = 'wiki.open'
const LAST_KEY = 'wiki.last'

export default function App() {
  const state = useSyncExternalStore(session.subscribe, session.getState)
  const anonymous = state.status === 'anonymous'
  const ready = state.status === 'ready'
  const toast = useToast()
  const [route, target, navigate] = useRoute()
  const current = typeof route === 'number' ? route : null
  const [tree, setTree] = useState<Tree | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [open, setOpen] = useState<ReadonlySet<number>>(() => new Set(read<number[]>(OPEN_KEY, [])))
  const [fresh, setFresh] = useState<number | null>(null)
  const [moving, setMoving] = useState<number | null>(null)
  const [drawer, setDrawer] = useState(false)
  const [searching, setSearching] = useState(false)
  const drawerId = useId()
  const drawerButton = useRef<HTMLButtonElement>(null)
  const creating = useRef(false)
  const currentRef = useRef(current)
  currentRef.current = current

  const closeDrawer = useCallback(() => setDrawer(false), [])
  useBackToClose(drawer, closeDrawer)

  useEffect(() => {
    if (!drawer) return
    document.getElementById(drawerId)?.focus()
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      setDrawer(false)
      drawerButton.current?.focus()
    }
    // A frame grown past the breakpoint shows the tree beside the page instead.
    const media = window.matchMedia(NARROW_MEDIA)
    document.addEventListener('keydown', onKeyDown)
    media.addEventListener('change', closeDrawer)
    return () => {
      document.removeEventListener('keydown', onKeyDown)
      media.removeEventListener('change', closeDrawer)
    }
  }, [drawer, drawerId, closeDrawer])

  const search = useCallback(() => {
    // It covers the tree, and Escape is for one of them.
    setDrawer(false)
    setSearching(true)
  }, [])
  const closeSearch = useCallback(() => setSearching(false), [])

  useEffect(() => {
    if (anonymous) return
    const onKeyDown = (event: KeyboardEvent) => {
      // Taken by the text, for a link.
      if (event.defaultPrevented || !isSearchKey(event)) return
      event.preventDefault()
      // Not over a dialog that waits for an answer.
      if (!document.querySelector('dialog[open]')) search()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [anonymous, search])

  // Numbered, so a slow, older answer can't overwrite a newer one.
  const loads = useRef(0)
  const loadTree = useCallback(async () => {
    const load = ++loads.current
    try {
      const pages = await api.tree()
      if (load !== loads.current) return
      setTree(new Tree(pages))
      setError(null)
    } catch (err) {
      if (load === loads.current) setError(err instanceof Error ? err.message : String(err))
    }
  }, [])

  // Everyone's changes, this page's too, come through the stream: the tree and what's shown follow.
  useEffect(() => {
    if (anonymous) return
    const abort = new AbortController()
    const refresh = (id: number | null) => {
      // Not one that's still loading for the first time.
      if (id !== null && getDraft(id)) openDraft(id).catch(() => {})
    }
    void watch((event) => {
      // Not a change of the page itself.
      if (event?.kind === 'comment') return commentsChanged(event.page_id)
      if (event === null || event.kind === 'restore') commentsChanged(null)
      void loadTree()
      if (event === null) {
        refresh(currentRef.current)
        refreshUnsaved()
      } else if (event.kind === 'delete' || event.kind === 'restore') {
        // Perhaps of a page the shown one is under.
        refresh(currentRef.current)
      } else if (event.version > (getDraft(event.page_id)?.getState().base.version ?? 0)) {
        refresh(event.page_id)
      }
    }, abort.signal)
    return () => abort.abort()
  }, [anonymous, loadTree])

  useEffect(() => {
    if (ready) resumeDrafts()
  }, [ready])

  useEffect(() => {
    const onHidden = () => document.visibilityState === 'hidden' && flushDrafts()
    const onLeave = (event: BeforeUnloadEvent) => {
      if (!anyUnsaved()) return
      flushDrafts()
      event.preventDefault()
    }
    document.addEventListener('visibilitychange', onHidden)
    window.addEventListener('beforeunload', onLeave)
    return () => {
      document.removeEventListener('visibilitychange', onHidden)
      window.removeEventListener('beforeunload', onLeave)
    }
  }, [])

  // Without a page in the URL: the one open last if it's still there, else the first.
  useEffect(() => {
    if (route !== null || !tree) return
    const next = tree.get(read<number | null>(LAST_KEY, null)) ?? tree.pages[0]
    if (next) navigate(next.id, true)
  }, [route, tree, navigate])

  useEffect(() => {
    if (current !== null) write(LAST_KEY, current)
  }, [current])

  const toggle = useCallback((ids: number[], show: boolean) => {
    setOpen((before) => {
      if (ids.every((id) => before.has(id) === show)) return before
      const after = new Set(before)
      for (const id of ids) {
        if (show) after.add(id)
        else after.delete(id)
      }
      write(OPEN_KEY, [...after])
      return after
    })
  }, [])

  // The page shown can be seen in the tree: when going to it, and when it moves.
  const above = current === null || !tree ? '' : tree.path(current).map((page) => page.id).join()
  useEffect(() => {
    if (above) toggle(above.split(',').map(Number), true)
  }, [current, above, toggle])

  const fail = (err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) })

  const openPage = useCallback(
    (id: number, heading: string | null = null) => {
      setDrawer(false)
      setFresh(null)
      navigate(id, false, heading)
      // Another page starts there anyway.
      if (id === currentRef.current && heading === null) document.querySelector('.wk-page')?.scrollTo(0, 0)
    },
    [navigate],
  )

  const create = async (parent: number | null) => {
    // Not twice on a double click.
    if (creating.current) return
    creating.current = true
    try {
      const page = await api.create('Untitled', parent)
      await loadTree()
      setDrawer(false)
      setFresh(page.id)
      navigate(page.id)
    } catch (err) {
      fail(err)
    } finally {
      creating.current = false
    }
  }

  const move = async (id: number, { parent, index }: Place) => {
    try {
      await api.move(id, parent, index)
      if (parent !== null) toggle([parent], true)
    } catch (err) {
      fail(err)
    }
    await loadTree()
  }

  const remove = async (id: number) => {
    const parent = tree?.get(id)?.parent_id ?? null
    try {
      await api.delete(id)
      toast({ message: 'Page deleted' })
      if (currentRef.current === id) {
        // To the one it was under, else to another one at the top.
        const next = parent ?? tree?.children(null).find((page) => page.id !== id)?.id ?? null
        if (next === null) {
          write(LAST_KEY, null)
          await loadTree()
        }
        navigate(next, true)
      }
    } catch (err) {
      fail(err)
    }
  }

  const restored = async (id: number) => {
    await loadTree()
    openPage(id)
  }

  const stuck = useSyncExternalStore(subscribeStuck, getStuck).filter((draft) => draft.id !== current)
  const wiki = useMemo(() => ({ tree, open: openPage }), [tree, openPage])

  if (anonymous) {
    return (
      <main className="wk-message">
        <EmptyState
          icon={<LockKeyhole />}
          title="Open the wiki in brxsys"
          description="The wiki needs to know who you are, which the system tells it when it's opened as one of its pages."
        />
      </main>
    )
  }

  const treeButton = (
    <IconButton
      ref={drawerButton}
      className="wk-tree-button"
      variant="ghost"
      label="Pages"
      icon={<PanelLeft />}
      aria-expanded={drawer}
      aria-controls={drawerId}
      onClick={() => setDrawer(true)}
    />
  )

  return (
    <Wiki value={wiki}>
      <div className="wk-app">
        <Sidebar
          id={drawerId}
          drawer={drawer}
          tree={tree}
          current={current}
          open={open}
          onToggle={(id, show) => toggle([id], show)}
          onOpen={openPage}
          onCreate={(parent) => void create(parent)}
          onMove={(id, place) => void move(id, place)}
          deleted={route === 'deleted'}
          onDeleted={() => {
            setDrawer(false)
            navigate('deleted')
          }}
          onSearch={search}
        />
        {drawer && <div className="wk-backdrop" aria-hidden onClick={closeDrawer} />}

        <div className="wk-main">
          {error && (
            <Banner title="Couldn't load the pages" actions={<Button size="sm" onClick={() => void loadTree()}>Retry</Button>}>
              {error}
            </Banner>
          )}
          {stuck.map((draft) => (
            <Banner
              key={draft.id}
              tone="peach"
              title={`Your changes to “${draft.getState().text.title || draft.getState().base.title}” aren't saved`}
              actions={
                <Button size="sm" onClick={() => openPage(draft.id)}>
                  Open the page
                </Button>
              }
            />
          ))}
          {tree && route === 'deleted' ? (
            <DeletedPages tree={tree} treeButton={treeButton} onRestored={restored} />
          ) : tree && current !== null ? (
            <PageView
              key={current}
              id={current}
              tree={tree}
              fresh={fresh === current}
              target={target}
              treeButton={treeButton}
              onOpen={openPage}
              onCreate={(parent) => void create(parent)}
              onMove={() => setMoving(current)}
              onDelete={() => remove(current)}
            />
          ) : (
            <main className="wk-page">
              <header className="wk-page-header">{treeButton}</header>
              {tree && !tree.pages.length && (
                <EmptyState
                  className="wk-message"
                  icon={<BookOpen />}
                  title="No pages yet"
                  description="Pages hold what you and your agents should know, nested as deep as you like."
                  action={
                    <Button variant="primary" icon={<Plus />} onClick={() => void create(null)}>
                      New page
                    </Button>
                  }
                />
              )}
            </main>
          )}
        </div>
        <SearchWindow
          open={searching}
          onClose={closeSearch}
          onPick={(id, heading) => {
            openPage(id, heading)
            closeSearch()
          }}
        />
        {tree && <MoveDialog tree={tree} page={moving} onClose={() => setMoving(null)} onMove={(id, place) => void move(id, place)} />}
      </div>
    </Wiki>
  )
}
