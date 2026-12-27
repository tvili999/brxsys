import { Banner, Button, EmptyState, useToast } from '@brxsys/ui-kit'
import { RotateCcw, Trash2 } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { api, type DeletedPage } from './api'
import { shortDate } from './history/list'
import { useSessionTitles, whoMade } from './history/sessions'
import { SessionLink, WhoIcon } from './history/Who'
import type { Tree } from './tree'

type Props = {
  /** Loaded again with every change, and so is this list. */
  tree: Tree
  treeButton: ReactNode
  /** Once a page is back. */
  onRestored: (id: number) => Promise<void>
}

const NONE: DeletedPage[] = []
const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** The pages that were deleted, to bring them back. */
export function DeletedPages({ tree, treeButton, onRestored }: Props) {
  const toast = useToast()
  const [pages, setPages] = useState<DeletedPage[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [restoring, setRestoring] = useState<number | null>(null)
  const titleOf = useSessionTitles(pages ?? NONE)

  // Numbered, so a slow, older answer can't overwrite a newer one.
  const loads = useRef(0)
  const load = useCallback(async () => {
    const now = ++loads.current
    try {
      const deleted = await api.deleted()
      if (now !== loads.current) return
      setPages(deleted)
      setError(null)
    } catch (err) {
      if (now === loads.current) setError(messageOf(err))
    }
  }, [])

  useEffect(() => {
    void load()
  }, [load, tree])

  const restore = async (page: DeletedPage) => {
    if (restoring !== null) return
    setRestoring(page.id)
    try {
      const { parent_id: parent } = await api.restore(page.id)
      toast({ message: parent === page.parent_id ? 'Page restored' : 'Page restored to the top, as the page it was under is deleted' })
      await onRestored(page.id)
    } catch (err) {
      toast({ tone: 'rose', message: messageOf(err) })
      await load()
    } finally {
      setRestoring(null)
    }
  }

  return (
    <main className="wk-page">
      <header className="wk-page-header">{treeButton}</header>
      {error && (
        <Banner className="wk-banner" title="Couldn't load the deleted pages" actions={<Button size="sm" onClick={() => void load()}>Retry</Button>}>
          {error}
        </Banner>
      )}
      {pages && (
        <div className="wk-doc">
          <h1 className="wk-title">Deleted pages</h1>
          {pages.length > 0 ? (
            <ul className="wk-deleted">
              {pages.map((page) => (
                <li key={page.id}>
                  <WhoIcon username={page.deleted_by} made={page} />
                  <div className="wk-deleted-text">
                    <span className="wk-deleted-title">{page.title}</span>
                    <span>
                      Deleted by {whoMade(page.deleted_by, page)}
                      {' · '}
                      <time dateTime={page.deleted_at} title={new Date(page.deleted_at).toLocaleString()}>
                        {shortDate(page.deleted_at)}
                      </time>
                      {page.subpages > 0 && ` · with ${page.subpages === 1 ? 'its subpage' : `${page.subpages} subpages`}`}
                    </span>
                    <SessionLink made={page} title={titleOf(page)} />
                  </div>
                  <Button size="sm" icon={<RotateCcw />} disabled={restoring !== null} aria-label={`Restore ${page.title}`} onClick={() => void restore(page)}>
                    Restore
                  </Button>
                </li>
              ))}
            </ul>
          ) : (
            <EmptyState icon={<Trash2 />} title="Nothing here" description="Pages that are deleted are kept here, with their subpages." />
          )}
        </div>
      )}
    </main>
  )
}
