import { cx } from '@brxsys/ui-kit'
import { useEffect, useLayoutEffect, useRef, useState, type ComponentProps, type ReactNode } from 'react'

type Props = {
  /** The button's accessible name. */
  label: string
  /** What the button shows. */
  button: ReactNode
  buttonClassName?: string
  /** The items; `close` closes the menu. */
  children: (close: () => void) => ReactNode
  /** Which edge of the button the menu lines up with. */
  align?: 'left' | 'right'
}

/** The least room kept between an open menu and the frame's edges. */
const EDGE = 8
/** The gap between a menu and its button (`.menu-popover`'s `top`/`bottom` in index.css). */
const GAP = 6

/**
 * Keeps an open menu within the frame: shifted sideways when it would stick out of an edge, and
 * opened above its button when it doesn't fit below and there's more room above. When it fits on
 * neither side, it's made as tall as the room on its side and scrolls inside itself.
 */
function place(popover: HTMLElement, button: HTMLElement) {
  popover.style.translate = ''
  popover.style.maxHeight = ''
  popover.classList.remove('menu-popover--up')
  const width = document.documentElement.clientWidth
  const rect = popover.getBoundingClientRect()
  let dx = 0
  if (rect.right > width - EDGE) dx = width - EDGE - rect.right
  if (rect.left + dx < EDGE) dx = EDGE - rect.left
  if (dx) popover.style.translate = `${dx}px 0`
  const anchor = button.getBoundingClientRect()
  const below = window.innerHeight - anchor.bottom - GAP - EDGE
  const above = anchor.top - GAP - EDGE
  if (rect.height <= below) return
  const up = above > below
  if (up) popover.classList.add('menu-popover--up')
  const room = Math.floor(up ? above : below)
  if (rect.height > room) popover.style.maxHeight = `${Math.max(room, 0)}px`
}

/** Where a key moves the focus among a menu's `count` items; `at` is -1 when it's on none. */
function step(key: string, at: number, count: number): number | null {
  if (key === 'ArrowDown') return (at + 1) % count
  if (key === 'ArrowUp') return at <= 0 ? count - 1 : at - 1
  if (key === 'Home') return 0
  if (key === 'End') return count - 1
  return null
}

/**
 * A button opening a menu below it (above when there's no room). The focus goes into the menu, where
 * the arrows, Home and End move it. Clicking outside, Escape or Tab closes it.
 */
export function Menu({ label, button, buttonClassName, children, align = 'right' }: Props) {
  const [open, setOpen] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  const popover = useRef<HTMLDivElement>(null)

  // Placed before it's painted, and again when the frame changes size (a rotation, the keyboard).
  useLayoutEffect(() => {
    if (!open) return
    const fit = () => popover.current && root.current && place(popover.current, root.current)
    fit()
    popover.current?.querySelector<HTMLElement>('[role=menuitem]')?.focus({ preventScroll: true })
    window.addEventListener('resize', fit)
    return () => window.removeEventListener('resize', fit)
  }, [open])

  useEffect(() => {
    if (!open) return
    const close = () => {
      trigger.current?.focus({ preventScroll: true })
      setOpen(false)
    }
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false)
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation()
        close()
        return
      }
      // On to what's next to the button.
      if (event.key === 'Tab') return close()
      const items = [...(popover.current?.querySelectorAll<HTMLElement>('[role=menuitem]') ?? [])]
      const next = items.length ? step(event.key, items.indexOf(document.activeElement as HTMLElement), items.length) : null
      if (next === null) return
      event.preventDefault()
      items[next].focus()
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [open])

  return (
    <div className="menu" ref={root}>
      <button
        ref={trigger}
        type="button"
        className={cx(buttonClassName, open && 'menu-button--open')}
        aria-label={label}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {button}
      </button>
      {open && (
        <div
          ref={popover}
          className={cx('menu-popover', `menu-popover--${align}`)}
          role="menu"
          aria-label={label}
          // A picked item goes away with the menu: a dialog it opens gives the focus back to the button.
          onClickCapture={() => trigger.current?.focus({ preventScroll: true })}
        >
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  )
}

/** An item of a menu: its icon and its label. */
export function MenuItem({ lead, className, children, ...props }: ComponentProps<'button'> & { lead?: ReactNode }) {
  return (
    <button type="button" role="menuitem" className={cx('menu-item', className)} {...props}>
      {lead}
      <span className="menu-item-label">{children}</span>
    </button>
  )
}
