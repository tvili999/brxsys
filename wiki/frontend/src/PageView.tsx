import { Banner, Button, copyText, cx, EmptyState, IconButton, Modal, useToast } from '@brxsys/ui-kit'
import { ChevronRight, Ellipsis, FileQuestion, FileText, FolderInput, History, Link2, MessageSquareText, Plus, Trash2 } from '@brxsys/ui-kit/icons'
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { api, ApiError, type Thread } from './api'
import { ChunkBoundary } from './ChunkBoundary'
import { CommentColumn, CommentSheet, LostThreads, ResolvedThreads } from './comments/Comments'
import type { Places } from './comments/stack'
import type { ThreadTools } from './comments/ThreadCard'
import { useThreads, written } from './comments/threads'
import type { DraftState, PageDraft } from './draft'
import { dropDraft, getDraft, openDraft } from './drafts'
import type { ThreadKey } from './editor/comments'
import type { EditorHandle } from './editor/Editor'
import { PageHistory } from './history/PageHistory'
import { useSessionTitles } from './history/sessions'
import { pageUrl } from './links'
import { PHONE_MEDIA, THREADS_MEDIA, useMedia } from './media'
import { Menu, MenuItem } from './Menu'
import type { Tree } from './tree'

/** Its own chunk: the tree and the title are there before it. */
const Editor = lazy(() => import('./editor/Editor'))

type Props = {
  id: number
  tree: Tree
  /** Just made here: its title is to be written. */
  fresh: boolean
  /** The heading to go to, a new object each time. */
  target: { heading: string } | null
  /** Opens the tree, on narrow frames. */
  treeButton: ReactNode
  onOpen: (id: number) => void
  onCreate: (parent: number) => void
  onMove: () => void
  onDelete: () => Promise<void>
}

/** Loads the page, and shows it once it's there. */
export function PageView(props: Props) {
  const { id, treeButton, target } = props
  const [draft, setDraft] = useState<PageDraft | null>(() => getDraft(id) ?? null)
  const [error, setError] = useState<{ missing: boolean; message: string } | null>(null)
  const [attempt, setAttempt] = useState(0)
  const [history, setHistory] = useState<'closed' | 'open' | 'left'>('closed')
  const leaveHistory = useCallback(() => setHistory('left'), [])

  // A heading is in the page as it is now.
  useEffect(() => {
    if (target) setHistory('closed')
  }, [target])

  useEffect(() => {
    let live = true
    openDraft(id).then(
      (opened) => live && setDraft(opened),
      (err: unknown) =>
        live && setError({ missing: err instanceof ApiError && err.status === 404, message: err instanceof Error ? err.message : String(err) }),
    )
    return () => {
      live = false
    }
  }, [id, attempt])

  if (draft && history === 'open') {
    const { tree, onOpen } = props
    const crumbs = <Crumbs tree={tree} id={id} title={draft.getState().base.title} onOpen={onOpen} />
    return <PageHistory id={id} version={tree.get(id)?.version} treeButton={treeButton} crumbs={crumbs} onClose={leaveHistory} />
  }
  if (draft) return <LoadedPage {...props} draft={draft} fromHistory={history === 'left'} onHistory={() => setHistory('open')} />
  const retry = () => {
    setError(null)
    setAttempt(attempt + 1)
  }
  return (
    <main className="wk-page">
      <header className="wk-page-header">{treeButton}</header>
      {error?.missing && <Missing />}
      {error && !error.missing && (
        <Banner title="Couldn't load the page" actions={<Button size="sm" onClick={retry}>Retry</Button>}>
          {error.message}
        </Banner>
      )}
    </main>
  )
}

const Missing = () => (
  <EmptyState
    className="wk-message"
    icon={<FileQuestion />}
    title="There's no such page"
    description="It was deleted, or never existed. Pick another one in the tree, or look in the deleted pages below it."
  />
)

const STATUS: Record<DraftState['status'], string> = {
  saved: 'Saved',
  unsaved: 'Saving…',
  saving: 'Saving…',
  failed: 'Not saved',
  conflict: 'Not saved',
  deleted: 'Deleted',
}

const NONE: Thread[] = []

type LoadedProps = Props & {
  draft: PageDraft
  /** Shown after the history was closed: the focus goes back to its button. */
  fromHistory: boolean
  onHistory: () => void
}

function LoadedPage({ id, tree, fresh, target, treeButton, onOpen, onCreate, onMove, onDelete, draft, fromHistory, onHistory }: LoadedProps) {
  const toast = useToast()
  const { text, base, status, conflict, problem } = useSyncExternalStore(draft.subscribe, draft.getState)
  const [deleting, setDeleting] = useState(false)
  const title = useRef<HTMLTextAreaElement>(null)
  const editor = useRef<EditorHandle>(null)
  /** Enter was pressed in the title before the editor was loaded. */
  const goOn = useRef(false)
  const setEditor = useCallback((handle: EditorHandle | null) => {
    editor.current = handle
    if (!handle || !goOn.current) return
    goOn.current = false
    handle.focus()
  }, [])
  const historyButton = useRef<HTMLButtonElement>(null)
  const [tools, setTools] = useState<HTMLElement | null>(null)
  const fail = (message: string) => toast({ tone: 'rose', message })
  const subpages = tree.children(id)
  const under = tree.countUnder(id)
  const name = base.title

  const { threads: loaded, load, put } = useThreads(id)
  const wide = useMedia(THREADS_MEDIA)
  const [active, setActive] = useState<ThreadKey | null>(null)
  const [places, setPlaces] = useState<Places>(new Map())
  /** The text a thread is being started on. */
  const [starting, setStarting] = useState<string | null>(null)
  const [showResolved, setShowResolved] = useState(false)
  // A deleted page's can't be seen, like the page.
  const all = status === 'deleted' ? NONE : loaded
  const threads = useMemo(() => all?.filter((thread) => thread.resolved_at === null) ?? null, [all])
  const resolved = useMemo(() => all?.filter((thread) => thread.resolved_at !== null) ?? NONE, [all])
  const titleOf = useSessionTitles(useMemo(() => all?.flatMap((thread) => thread.comments) ?? [], [all]))

  const endNew = (thread?: number) => {
    editor.current?.endNew(thread)
    setStarting(null)
    setActive(thread ?? null)
  }
  const activate = (thread: ThreadKey | null) => {
    // One that nothing was written in goes by itself.
    if (starting !== null && thread !== 'new' && !written.get(`new:${id}`)?.trim()) endNew()
    setActive(thread)
  }
  const reopened = (thread: Thread) => {
    put(thread)
    setShowResolved(false)
    setActive(thread.id)
  }
  const reopen = (thread: Thread) =>
    api.reopen(thread.id).then(reopened, (err: unknown) => {
      fail(err instanceof Error ? err.message : String(err))
      return load()
    })
  const threadTools: ThreadTools = {
    titleOf,
    put,
    load,
    onResolved: (thread) => {
      put(thread)
      setActive(null)
      toast({ message: 'Thread resolved', action: { label: 'Reopen', onClick: () => void reopen(thread) } })
    },
  }
  const shared = { active, tools: threadTools, onActivate: activate }
  const newThread =
    starting === null
      ? null
      : {
          page: id,
          quote: starting,
          onSubmit: async (body: string) => {
            const anchor = editor.current?.newAnchor()
            if (!anchor) throw new Error('the text it’s about is gone')
            const thread = await api.startThread(id, anchor, body)
            put(thread)
            endNew(thread.id)
          },
          onCancel: () => {
            endNew()
            editor.current?.focus()
          },
        }

  useEffect(() => {
    if (fresh) title.current?.select()
  }, [fresh])

  useEffect(() => {
    if (fromHistory) historyButton.current?.focus()
  }, [fromHistory])

  // What's typed is saved when leaving the page, too.
  useEffect(() => () => void draft.flush(), [draft])

  // The title takes the lines it needs.
  useEffect(() => {
    const field = title.current
    if (!field) return
    const fit = () => {
      field.style.height = '0'
      field.style.height = `${field.scrollHeight}px`
    }
    fit()
    window.addEventListener('resize', fit)
    return () => window.removeEventListener('resize', fit)
  }, [text.title])

  // Deleted elsewhere, and nothing of it here that isn't in its history.
  if (status === 'deleted' && !draft.unsaved) {
    return (
      <main className="wk-page">
        <header className="wk-page-header">{treeButton}</header>
        <Missing />
      </main>
    )
  }

  const copyMine = async () => {
    const copied = await copyText(`# ${text.title}\n\n${text.content}`)
    if (copied) toast({ message: 'Text copied' })
    else fail("Couldn't copy the text")
  }

  return (
    <main className="wk-page">
      <header className="wk-page-header">
        {treeButton}
        <Crumbs tree={tree} id={id} title={name} onOpen={onOpen} />
        <span className={`wk-status wk-status--${status}`}>{STATUS[status]}</span>
        <span ref={setTools} className="wk-tools" />
        {status !== 'deleted' && <IconButton ref={historyButton} className="wk-history-button" variant="ghost" label="History" icon={<History />} onClick={onHistory} />}
        {status !== 'deleted' && (
          <Menu label="Page actions" button={<Ellipsis aria-hidden />} buttonClassName="wk-menu-button">
            {(close) => (
              <>
                <MenuItem lead={<FolderInput aria-hidden />} onClick={() => (close(), onMove())}>
                  Move
                </MenuItem>
                <MenuItem
                  lead={<Link2 aria-hidden />}
                  onClick={async () => {
                    close()
                    if (await copyText(pageUrl(id))) toast({ message: 'Link copied' })
                    else fail("Couldn't copy the link")
                  }}
                >
                  Copy link
                </MenuItem>
                {resolved.length > 0 && (
                  <MenuItem lead={<MessageSquareText aria-hidden />} onClick={() => (close(), setShowResolved(true))}>
                    Resolved comments ({resolved.length})
                  </MenuItem>
                )}
                <MenuItem className="menu-item--danger" lead={<Trash2 aria-hidden />} onClick={() => (close(), setDeleting(true))}>
                  Delete
                </MenuItem>
              </>
            )}
          </Menu>
        )}
      </header>

      {conflict && (
        <Banner
          className="wk-banner"
          tone="peach"
          title={`${conflict.updated_by} changed this page while you were editing it`}
          actions={
            <div className="wk-banner-actions">
              <Button size="sm" onClick={() => draft.takeTheirs()}>
                Load the other version
              </Button>
              <Button size="sm" variant="primary" onClick={() => void draft.saveMine()}>
                Save mine over it
              </Button>
            </div>
          }
        >
          Your text is still here, but not saved. Loading the other version drops it; saving it keeps the other one in the page's history.
        </Banner>
      )}
      {status === 'deleted' && (
        <Banner
          className="wk-banner"
          title="This page was deleted while you were editing it"
          actions={
            <div className="wk-banner-actions">
              <Button size="sm" onClick={() => void copyMine()}>
                Copy my text
              </Button>
              <Button
                size="sm"
                variant="danger"
                onClick={() => {
                  draft.takeSaved()
                  dropDraft(id)
                }}
              >
                Drop it
              </Button>
            </div>
          }
        >
          Your last changes aren't saved. They're kept here until you drop them, and saved if someone restores the page.
        </Banner>
      )}
      {status === 'failed' && (
        <Banner className="wk-banner" title="Your changes aren't saved" actions={<Button size="sm" onClick={() => void draft.flush()}>Try again</Button>}>
          {problem}
        </Banner>
      )}

      <div
        className={cx('wk-body', wide && [...places.values()].some(Boolean) && 'wk-body--threads')}
        onPointerDown={(event) => {
          // The text tells itself what a click on it is for.
          if (!(event.target as Element).closest('.wk-thread, .wk-editor, dialog')) activate(null)
        }}
      >
        <article className="wk-doc">
          <textarea
            ref={title}
            className="wk-title"
            rows={1}
            maxLength={200}
            value={text.title}
            placeholder="Title"
            aria-label="Title"
            onChange={(event) => draft.edit({ title: event.target.value.replace(/[\r\n]+/g, ' ') })}
            onBlur={() => {
              draft.tidyTitle()
              void draft.flush()
            }}
            onKeyDown={(event) => {
              if (event.key !== 'Enter' || event.nativeEvent.isComposing) return
              event.preventDefault()
              if (editor.current) editor.current.focus()
              else goOn.current = true
            }}
          />
          <ChunkBoundary note="The editor didn't load. What you typed is kept.">
            <Suspense fallback={<div className="wk-loading" role="status" aria-label="Loading the text" />}>
              <Editor
                ref={setEditor}
                value={text.content}
                onChange={(content) => draft.edit({ content })}
                onLate={(markdown) => {
                  const { content } = draft.getState().text
                  draft.edit({ content: content.trim() ? `${content.trimEnd()}\n\n${markdown}\n` : markdown })
                }}
                onError={fail}
                tools={tools}
                target={target}
                comments={{
                  page: id,
                  threads,
                  active,
                  saved: status === 'saved' ? base.version : null,
                  onActivate: activate,
                  onStart: () => {
                    setStarting(editor.current?.newAnchor()?.quote ?? '')
                    setActive('new')
                  },
                  onPlaced: setPlaces,
                }}
              />
            </Suspense>
          </ChunkBoundary>

          {status !== 'deleted' && (
            <section className="wk-subpages">
              <h2>Subpages</h2>
              <ul>
                {subpages.map((page) => (
                  <li key={page.id}>
                    <button type="button" onClick={() => onOpen(page.id)}>
                      <FileText aria-hidden />
                      <span>{page.title}</span>
                      <ChevronRight aria-hidden />
                    </button>
                  </li>
                ))}
                <li>
                  <button type="button" className="wk-new-subpage" onClick={() => onCreate(id)}>
                    <Plus aria-hidden />
                    <span>New subpage</span>
                  </button>
                </li>
              </ul>
            </section>
          )}
          <LostThreads {...shared} threads={threads?.filter((thread) => places.get(thread.id) === null) ?? NONE} />
        </article>
        {wide ? (
          <CommentColumn {...shared} threads={threads ?? NONE} places={places} starting={newThread} />
        ) : (
          <CommentSheet {...shared} threads={threads?.filter((thread) => places.get(thread.id)) ?? NONE} starting={newThread} />
        )}
      </div>

      <ResolvedThreads open={showResolved} onClose={() => setShowResolved(false)} threads={resolved} onReopen={reopen} tools={threadTools} />

      <Modal
        open={deleting}
        onClose={() => setDeleting(false)}
        icon={<Trash2 />}
        tone="rose"
        title={`Delete “${name}”?`}
        description={
          under
            ? `Its ${under === 1 ? 'subpage goes' : `${under} subpages go`} with it. They're hidden, not erased: the page can be restored with them from the deleted pages.`
            : "It's hidden, not erased: it can be restored from the deleted pages."
        }
        actions={
          <>
            <Button variant="ghost" onClick={() => setDeleting(false)}>
              Keep it
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                setDeleting(false)
                // What's typed goes into its versions first.
                void draft.flush().then(onDelete)
              }}
            >
              Delete page
            </Button>
          </>
        }
      />
    </main>
  )
}

/** The pages this one is under, with those in the middle in a menu when there's no room for all. */
function Crumbs({ tree, id, title, onOpen }: { tree: Tree; id: number; title: string; onOpen: (id: number) => void }) {
  const phone = useMedia(PHONE_MEDIA)
  const path = tree.path(id)
  const shown = phone ? 1 : 3
  const first = phone ? 0 : 1
  const hidden = path.length > shown ? path.slice(first, path.length - (shown - first)) : []
  const crumb = (page: { id: number; title: string }) => (
    <li key={page.id}>
      <button type="button" onClick={() => onOpen(page.id)}>
        {page.title}
      </button>
      <ChevronRight aria-hidden />
    </li>
  )
  return (
    <nav className="wk-crumbs" aria-label="Breadcrumb">
      <ol>
        {(hidden.length ? path.slice(0, first) : path).map(crumb)}
        {hidden.length > 0 && (
          <>
            <li className="wk-crumbs-more">
              <Menu label="More pages above" button="…" align="left">
                {(close) =>
                  hidden.map((page) => (
                    <MenuItem key={page.id} lead={<FileText aria-hidden />} onClick={() => (close(), onOpen(page.id))}>
                      {page.title}
                    </MenuItem>
                  ))
                }
              </Menu>
              <ChevronRight aria-hidden />
            </li>
            {path.slice(path.length - (shown - first)).map(crumb)}
          </>
        )}
        <li aria-current="page">
          <span>{title}</span>
        </li>
      </ol>
    </nav>
  )
}
