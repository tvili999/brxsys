import { Banner, Button, cx, IconButton, Modal, useBackToClose, useToast } from '@brxsys/ui-kit'
import { History, RotateCcw, X } from '@brxsys/ui-kit/icons'
import { lazy, Suspense, useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { api, ApiError, type Version, type VersionSummary } from '../api'
import { getDraft, openDraft } from '../drafts'
import { NARROW_MEDIA, useMedia } from '../media'
import { ChunkBoundary } from '../ChunkBoundary'
import { hasOlder, PART, pickedOf, shortDate, withNewest } from './list'
import { useSessionTitles, whoMade } from './sessions'
import { SessionLink, WhoIcon } from './Who'

/** Its own chunk, with the editor's Markdown. */
const Compare = lazy(() => import('./Compare'))

type Props = {
  id: number
  /** The page's version in the tree: when it changes, there's a new change to show. */
  version: number | undefined
  treeButton: ReactNode
  crumbs: ReactNode
  onClose: () => void
}

type Shown = { version: Version; before: Version | null }

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err))
const NONE: VersionSummary[] = []

/** A page's changes, and the page as each left it, with a way back to before it. */
export function PageHistory({ id, version, treeButton, crumbs, onClose }: Props) {
  const toast = useToast()
  const narrow = useMedia(NARROW_MEDIA)
  const [versions, setVersions] = useState<VersionSummary[] | null>(null)
  const [picked, setPicked] = useState<number | null>(null)
  const [shown, setShown] = useState<Shown | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [older, setOlder] = useState(false)
  const [busy, setBusy] = useState(false)
  /** What's asked about, as it was then: a change that comes meanwhile isn't undone unseen. */
  const [asking, setAsking] = useState<Version | null>(null)
  /** Whether the list is over the page, on narrow frames. */
  const [listed, setListed] = useState(true)
  const panel = useRef<HTMLElement>(null)
  const heading = useId()
  const titleOf = useSessionTitles(versions ?? NONE)
  useBackToClose(true, onClose)

  // Numbered, so a slow, older answer can't overwrite a newer one.
  const loads = useRef(0)
  const load = useCallback(async () => {
    const now = ++loads.current
    try {
      // What was typed right before is a change too.
      await getDraft(id)?.flush()
      const newest = await api.versions(id)
      if (now !== loads.current) return
      setVersions((old) => withNewest(old ?? [], newest))
      // What's looked at stays when a new change comes.
      setPicked((before) => before ?? newest[0]?.version ?? null)
      setError(null)
    } catch (err) {
      if (now === loads.current) setError(messageOf(err))
    }
  }, [id])

  useEffect(() => {
    void load()
  }, [load, version])

  const current = pickedOf(versions ?? [], picked)
  const number = current?.version
  const latest = versions?.[0]?.version
  useEffect(() => {
    if (number === undefined) return
    let live = true
    const show = async () => {
      const version = await api.version(id, number)
      const before = version.previous === null ? null : await api.version(id, version.previous)
      if (!live) return
      setShown({ version, before })
      setError(null)
    }
    show().catch((err: unknown) => {
      if (!live) return
      // Saved again meanwhile: it has another number in the list now.
      if (err instanceof ApiError && err.status === 404) void load()
      else setError(messageOf(err))
    })
    return () => {
      live = false
    }
    // `latest`: how many came later changes with it.
  }, [id, number, latest, load])

  // Into the list, wherever it was opened from.
  useEffect(() => {
    if (listed) panel.current?.focus({ preventScroll: true })
  }, [listed])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      // A dialog takes its own.
      if (event.key === 'Escape' && !event.defaultPrevented && !document.querySelector('dialog[open]')) onClose()
    }
    document.addEventListener('keydown', onKeyDown)
    return () => document.removeEventListener('keydown', onKeyDown)
  }, [onClose])

  const loadOlder = async () => {
    if (older || !versions?.length) return
    setOlder(true)
    try {
      const end = versions.at(-1)!.version
      const part = await api.versions(id, end)
      setVersions((now) => (now?.at(-1)?.version === end ? [...now, ...part] : now))
    } catch (err) {
      toast({ tone: 'rose', message: messageOf(err) })
    } finally {
      setOlder(false)
    }
  }

  // Only what's on the screen can be gone back from, not one that's still loading.
  const ready = shown !== null && shown.version.version === number ? shown.version : null

  const goBack = async ({ version, latest }: Version) => {
    setAsking(null)
    if (busy) return
    setBusy(true)
    try {
      const page = await api.revert(id, version, latest)
      const why = page.stays ? `The page stays where it is, as ${page.stays}.` : ''
      if (page.version === latest) toast({ tone: 'blue', message: why || 'The page is already as it was before this change.' })
      else {
        toast({ message: `The page is as it was before the change. ${why}`.trim() })
        setPicked(page.version)
      }
      // An open draft of it follows; the page itself is loaded again when it's shown.
      await Promise.all([load(), openDraft(id).catch(() => {})])
    } catch (err) {
      const stale = err instanceof ApiError && err.status === 409
      toast({ tone: 'rose', message: stale ? 'The page was changed meanwhile, so nothing was done. See what changed first.' : messageOf(err) })
      if (stale) await load()
    } finally {
      setBusy(false)
    }
  }

  const later = asking?.later ?? 0
  const moved = shown && (['move', 'delete', 'restore'].includes(shown.version.kind) || (shown.before && shown.before.parent_id !== shown.version.parent_id))

  return (
    <main className="wk-page wk-page--history">
      <header className="wk-page-header">
        {treeButton}
        {crumbs}
        {narrow && <IconButton variant="ghost" label="List of changes" icon={<History />} aria-expanded={listed} onClick={() => setListed(true)} />}
        {current && current.kind !== 'create' && (
          <Button
            variant="primary"
            size="sm"
            icon={<RotateCcw />}
            disabled={!ready || busy}
            aria-label="Go back to before this"
            onClick={() => ready && (ready.later ? setAsking(ready) : void goBack(ready))}
          >
            {narrow ? 'Go back' : 'Go back to before this'}
          </Button>
        )}
        {narrow && <IconButton variant="ghost" label="Close the history" icon={<X />} onClick={onClose} />}
      </header>

      <div className="wk-history-body">
        <div className="wk-history-page" tabIndex={0} role="region" aria-label="The page after the change" aria-busy={!ready}>
          {error && (
            <Banner className="wk-banner" title="Couldn't load the history" actions={<Button size="sm" onClick={() => void load()}>Retry</Button>}>
              {error}
            </Banner>
          )}
          <article className="wk-doc">
            {moved && <p className="wk-change-note">{shown.version.summary}</p>}
            {shown ? (
              <ChunkBoundary>
                <Suspense fallback={<div className="wk-loading" role="status" aria-label="Loading the page" />}>
                  <Compare before={shown.before} after={shown.version} />
                </Suspense>
              </ChunkBoundary>
            ) : (
              !error && <div className="wk-loading" role="status" aria-label="Loading the page" />
            )}
          </article>
        </div>

        {narrow && listed && <div className="wk-backdrop" aria-hidden onClick={() => setListed(false)} />}
        <aside ref={panel} className={cx('wk-history', listed && 'wk-history--open')} tabIndex={-1} aria-labelledby={heading}>
          <div className="wk-history-header">
            <h2 id={heading}>History</h2>
            <IconButton variant="ghost" size="sm" label="Close" icon={<X />} onClick={onClose} />
          </div>
          <ol>
            {versions?.map((change) => (
              <li key={change.version} className={cx('wk-change', change === current && 'wk-change--current')}>
                <button
                  type="button"
                  aria-current={change === current || undefined}
                  onClick={() => {
                    setPicked(change.version)
                    if (narrow) setListed(false)
                  }}
                >
                  <WhoIcon username={change.username} made={change} />
                  <span className="wk-change-who">{whoMade(change.username, change)}</span>
                  <time dateTime={change.updated_at} title={new Date(change.updated_at).toLocaleString()}>
                    {shortDate(change.updated_at)}
                  </time>
                  <span className="wk-change-what">{change.summary}</span>
                </button>
                <SessionLink made={change} title={titleOf(change)} />
              </li>
            ))}
          </ol>
          {versions && hasOlder(versions) && (
            <Button variant="ghost" size="sm" disabled={older} onClick={() => void loadOlder()}>
              {older ? 'Loading…' : `Show ${PART} older changes`}
            </Button>
          )}
        </aside>
      </div>

      <Modal
        open={asking !== null}
        onClose={() => setAsking(null)}
        icon={<RotateCcw />}
        title="Go back to before this change?"
        description={`${later === 1 ? 'One later change is' : `${later} later changes are`} undone with it. Everything stays in the history, so you can go back from this too.`}
        actions={
          <>
            <Button variant="ghost" onClick={() => setAsking(null)}>
              Keep the page
            </Button>
            <Button variant="primary" onClick={() => asking && void goBack(asking)}>
              Undo {later + 1} changes
            </Button>
          </>
        }
      />
    </main>
  )
}
