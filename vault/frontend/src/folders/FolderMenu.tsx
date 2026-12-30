import { IconButton } from '@brxsys/ui-kit'
import { Ellipsis, FolderInput, FolderPlus, Pencil, Plus, Trash2 } from '@brxsys/ui-kit/icons'
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import './menu.css'

const EDGE = 8
const GAP = 4

export type FolderAction = 'new-secret' | 'new-folder' | 'rename' | 'move' | 'delete'

const ITEMS: { action: FolderAction; label: string; icon: ReactNode }[] = [
  { action: 'new-secret', label: 'New secret here', icon: <Plus aria-hidden /> },
  { action: 'new-folder', label: 'New folder here', icon: <FolderPlus aria-hidden /> },
  { action: 'rename', label: 'Rename', icon: <Pencil aria-hidden /> },
  { action: 'move', label: 'Move', icon: <FolderInput aria-hidden /> },
  { action: 'delete', label: 'Delete', icon: <Trash2 aria-hidden /> },
]

function placeAt(menu: HTMLElement, button: HTMLElement) {
  const anchor = button.getBoundingClientRect()
  const below = window.innerHeight - anchor.bottom - GAP - EDGE
  const above = anchor.top - GAP - EDGE
  const opensUp = menu.scrollHeight > below && above > below
  menu.style.maxHeight = `${Math.max(opensUp ? above : below, 0)}px`
  menu.style.right = `${Math.max(document.documentElement.clientWidth - anchor.right, EDGE)}px`
  menu.style.top = opensUp ? 'auto' : `${anchor.bottom + GAP}px`
  menu.style.bottom = opensUp ? `${window.innerHeight - anchor.top + GAP}px` : 'auto'
}

function focusByKey(event: KeyboardEvent<HTMLElement>) {
  const items = [...event.currentTarget.querySelectorAll('button')]
  const at = items.findIndex((item) => item === document.activeElement)
  const targets: Record<string, number> = {
    ArrowDown: (at + 1) % items.length,
    ArrowUp: (at <= 0 ? items.length : at) - 1,
    Home: 0,
    End: items.length - 1,
  }
  const target = targets[event.key]
  if (target === undefined) return
  event.preventDefault()
  items[target].focus()
}

export function FolderMenu({ name, onPick }: { name: string; onPick: (action: FolderAction) => void }) {
  const id = useId()
  const button = useRef<HTMLButtonElement>(null)
  const menu = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)

  useEffect(() => {
    if (!open) return
    const place = () => {
      if (menu.current && button.current) placeAt(menu.current, button.current)
    }
    const frame = requestAnimationFrame(() => {
      place()
      menu.current?.querySelector('button')?.focus({ preventScroll: true })
    })
    window.addEventListener('scroll', place)
    window.addEventListener('resize', place)
    return () => {
      cancelAnimationFrame(frame)
      window.removeEventListener('scroll', place)
      window.removeEventListener('resize', place)
    }
  }, [open])

  const beforeToggle = (opens: boolean) => {
    if (!opens && menu.current?.contains(document.activeElement)) button.current?.focus({ preventScroll: true })
    setOpen(opens)
  }

  const pick = (action: FolderAction) => {
    menu.current?.hidePopover()
    onPick(action)
  }

  return (
    <>
      <IconButton
        ref={button}
        className="folder-menu-button"
        size="sm"
        variant="ghost"
        label={`Actions for ${name}`}
        icon={<Ellipsis />}
        aria-haspopup="menu"
        aria-expanded={open}
        popoverTarget={id}
      />
      <div
        ref={menu}
        id={id}
        popover="auto"
        role="menu"
        aria-label={name}
        className="folder-menu"
        onBeforeToggle={(event) => beforeToggle(event.newState === 'open')}
        onKeyDown={focusByKey}
      >
        {open &&
          ITEMS.map(({ action, label, icon }) => (
            <button
              key={action}
              type="button"
              role="menuitem"
              className={`folder-menu-item folder-menu-item--${action}`}
              onClick={() => pick(action)}
            >
              {icon}
              {label}
            </button>
          ))}
      </div>
    </>
  )
}
