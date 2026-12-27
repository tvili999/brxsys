import { cx, IconButton } from '@brxsys/ui-kit'
import { ChevronDown, ChevronRight, FileText, Plus, Search, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, type DragEvent, type ReactNode } from 'react'
import type { TreePage } from './api'
import { SEARCH_KEY } from './keys'
import { pageUrl } from './links'
import { dropPlace, indent, zoneAt, type Place, type Tree, type Zone } from './tree'

type Props = {
  tree: Tree | null
  current: number | null
  /** The pages whose subpages are shown. */
  open: ReadonlySet<number>
  onToggle: (id: number, open: boolean) => void
  onOpen: (id: number) => void
  onCreate: (parent: number | null) => void
  onMove: (id: number, place: Place) => void
  /** Whether the deleted pages are shown. */
  deleted: boolean
  onDeleted: () => void
  onSearch: () => void
  id: string
  /** Shown as a panel over the page, on narrow frames. */
  drawer: boolean
}

/** How long something is held over a closed page before its subpages show. */
const SPRING_MS = 700

/** The tree of pages. A page is dragged onto another to go under it, or between two. */
export function Sidebar({ tree, current, open, onToggle, onOpen, onCreate, onMove, deleted, onDeleted, onSearch, id, drawer }: Props) {
  const [dragging, setDragging] = useState<number | null>(null)
  /** Where the dragged page would land: on a row's zone, or below them all. */
  const [over, setOver] = useState<{ id: number; zone: Zone } | 'end' | null>(null)
  const spring = useRef<{ id: number; timer: number } | null>(null)
  const list = useRef<HTMLUListElement>(null)
  const loaded = tree !== null

  useEffect(() => {
    if (loaded) list.current?.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest' })
  }, [current, loaded, drawer])

  const stopSpring = () => {
    if (spring.current) window.clearTimeout(spring.current.timer)
    spring.current = null
  }

  const endDrag = () => {
    stopSpring()
    setDragging(null)
    setOver(null)
  }

  const isOpen = (page: TreePage) => open.has(page.id) && tree!.children(page.id).length > 0

  const hover = (event: DragEvent<HTMLElement>, page: TreePage) => {
    const box = event.currentTarget.getBoundingClientRect()
    const zone = zoneAt(event.clientY - box.top, box.height)
    return { zone, place: dragging === null ? null : dropPlace(tree!, dragging, page.id, zone, isOpen(page)) }
  }

  const row = (page: TreePage, depth: number) => {
    const children = tree!.children(page.id)
    const expanded = isOpen(page)
    const zone = over !== null && over !== 'end' && over.id === page.id ? over.zone : null
    return (
      <div
        className={cx(
          'wk-row',
          page.id === current && 'wk-row--current',
          page.id === dragging && 'wk-row--dragged',
          zone && `wk-row--${zone}`,
        )}
        style={{ paddingLeft: 8 + indent(depth) }}
        draggable
        onDragStart={(event) => {
          event.dataTransfer.effectAllowed = 'move'
          // Dropped on a text it's a link to the page; Firefox only starts a drag that carries data.
          event.dataTransfer.setData('text/plain', pageUrl(page.id))
          setDragging(page.id)
        }}
        onDragEnd={endDrag}
        onDragOver={(event) => {
          if (dragging === null) return
          const { zone, place } = hover(event, page)
          if (spring.current?.id !== page.id || zone !== 'inside') stopSpring()
          if (!place) return setOver(null)
          event.preventDefault()
          event.dataTransfer.dropEffect = 'move'
          if (over === null || over === 'end' || over.id !== page.id || over.zone !== zone) setOver({ id: page.id, zone })
          if (zone === 'inside' && children.length && !expanded && !spring.current) {
            const timer = window.setTimeout(() => onToggle(page.id, true), SPRING_MS)
            spring.current = { id: page.id, timer }
          }
        }}
        onDragLeave={(event) => {
          if (event.currentTarget.contains(event.relatedTarget as Node | null)) return
          stopSpring()
          setOver(null)
        }}
        onDrop={(event) => {
          if (dragging === null) return
          event.preventDefault()
          const { place } = hover(event, page)
          if (place) onMove(dragging, place)
          endDrag()
        }}
      >
        {children.length ? (
          <button
            type="button"
            className="wk-chevron"
            aria-expanded={expanded}
            aria-label={`Subpages of ${page.title}`}
            onClick={() => onToggle(page.id, !expanded)}
          >
            {expanded ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
          </button>
        ) : (
          <span className="wk-chevron" />
        )}
        <a
          href={pageUrl(page.id)}
          draggable={false}
          title={page.title}
          aria-current={page.id === current ? 'page' : undefined}
          onClick={(event) => {
            if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
            event.preventDefault()
            onOpen(page.id)
          }}
        >
          <FileText aria-hidden />
          <span>{page.title}</span>
        </a>
        <IconButton
          className="wk-add"
          variant="ghost"
          size="sm"
          label={`New subpage of ${page.title}`}
          icon={<Plus />}
          onClick={() => onCreate(page.id)}
        />
      </div>
    )
  }

  const level = (parent: number | null, depth: number): ReactNode =>
    tree!.children(parent).map((page) => (
      <li key={page.id}>
        {row(page, depth)}
        {isOpen(page) && <ul>{level(page.id, depth + 1)}</ul>}
      </li>
    ))

  const last = tree?.children(null).filter((page) => page.id !== dragging).length ?? 0

  return (
    <nav className={cx('wk-sidebar', drawer && 'wk-sidebar--open')} id={id} tabIndex={-1} aria-label="Pages">
      <button type="button" className="wk-search-box" aria-haspopup="dialog" onClick={onSearch}>
        <Search aria-hidden />
        <span>Search</span>
        <kbd className="wk-key">{SEARCH_KEY}</kbd>
      </button>
      <div className="wk-sidebar-header">
        <h2>Pages</h2>
        <IconButton variant="ghost" size="sm" label="New page" icon={<Plus />} onClick={() => onCreate(null)} />
      </div>
      <ul className="wk-tree" ref={list}>
        {tree && level(null, 0)}
        {/* The rest of the panel: a page dropped here goes last at the top. */}
        <li
          className={cx('wk-tree-end', over === 'end' && 'wk-tree-end--over')}
          aria-hidden
          onDragOver={(event) => {
            if (dragging === null) return
            event.preventDefault()
            event.dataTransfer.dropEffect = 'move'
            setOver('end')
          }}
          onDragLeave={() => setOver(null)}
          onDrop={(event) => {
            if (dragging === null) return
            event.preventDefault()
            onMove(dragging, { parent: null, index: last })
            endDrag()
          }}
        />
      </ul>
      <button type="button" className="wk-deleted-link" aria-current={deleted ? 'page' : undefined} onClick={onDeleted}>
        <Trash2 aria-hidden />
        Deleted pages
      </button>
    </nav>
  )
}
