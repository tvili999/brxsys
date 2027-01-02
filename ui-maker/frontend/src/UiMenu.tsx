import { Button, cx, Field, IconButton } from '@brxsys/ui-kit'
import { Ellipsis, Undo2, Wrench } from '@brxsys/ui-kit/icons'
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'

/** As much as the backend takes. */
const MAX_WRONG_CHARS = 2_000

type Props = {
  /** What's to say about the UI, next to the button. */
  status: ReactNode
  /** Why the user can't have the UI fixed now, or null when they can. */
  whyNotFixable: string | null
  onFix: (wrong: string) => void
  /** Without it there's nothing to go back to. */
  onGoBack?: () => void
}

/**
 * The bar above a generated UI, with its three-dot menu. The menu and the field for what's wrong
 * open between the bar and the UI and move it down: over it they'd cover it, and in a low frame
 * they'd be cut off.
 */
export function UiMenu({ status, whyNotFixable, onFix, onGoBack }: Props) {
  const id = useId()
  const [open, setOpen] = useState<'menu' | 'field' | null>(null)
  const button = useRef<HTMLButtonElement>(null)

  const close = () => {
    button.current?.focus({ preventScroll: true })
    setOpen(null)
  }
  const pick = (action: () => void) => () => {
    close()
    action()
  }

  return (
    <div className="ui-bar">
      <div className="ui-bar-line">
        <div className="ui-bar-status">{status}</div>
        <IconButton
          ref={button}
          size="sm"
          variant="ghost"
          label="UI menu"
          icon={<Ellipsis />}
          aria-haspopup="menu"
          aria-expanded={open === 'menu'}
          aria-controls={open === 'menu' ? id : undefined}
          // Taking the focus from the menu would close it, and the click would open it again.
          onMouseDown={(event) => open === 'menu' && event.preventDefault()}
          onClick={() => setOpen(open === null ? 'menu' : null)}
        />
      </div>
      {open === 'menu' && (
        <Items id={id} onClose={close} onLeave={() => setOpen((open) => (open === 'menu' ? null : open))}>
          <Item
            icon={<Wrench aria-hidden />}
            hint={whyNotFixable}
            onClick={() => whyNotFixable === null && setOpen('field')}
          >
            Something’s wrong
          </Item>
          {onGoBack && (
            <Item icon={<Undo2 aria-hidden />} onClick={pick(onGoBack)}>
              Go back to the one before
            </Item>
          )}
        </Items>
      )}
      {open === 'field' && (
        <WrongField
          canSend={whyNotFixable === null}
          onSend={(wrong) => pick(() => onFix(wrong))()}
          onCancel={close}
        />
      )}
    </div>
  )
}

type ItemsProps = {
  id: string
  /** Closed by a key, which gives the focus back. */
  onClose: () => void
  /** The focus went elsewhere, also into the UI's frame, whose clicks this page doesn't hear. */
  onLeave: () => void
  children: ReactNode
}

function Items({ id, onClose, onLeave, children }: ItemsProps) {
  const menu = useRef<HTMLDivElement>(null)
  const items = () => [...menu.current!.querySelectorAll('button')]

  useEffect(() => menu.current?.querySelector('button')?.focus({ preventScroll: true }), [])

  const onKeyDown = (event: KeyboardEvent) => {
    // Tab goes on from the button.
    if (event.key === 'Escape' || event.key === 'Tab') return onClose()
    const all = items()
    const at = all.findIndex((item) => item === document.activeElement)
    const targets: Record<string, number> = {
      ArrowDown: (at + 1) % all.length,
      ArrowUp: (at <= 0 ? all.length : at) - 1,
      Home: 0,
      End: all.length - 1,
    }
    if (targets[event.key] === undefined) return
    event.preventDefault()
    all[targets[event.key]].focus()
  }

  return (
    <div
      ref={menu}
      id={id}
      role="menu"
      aria-label="UI menu"
      className="ui-menu"
      onKeyDown={onKeyDown}
      // Safari doesn't focus a clicked button: the menu would close before the click.
      onMouseDown={(event) => event.preventDefault()}
      onBlur={(event) => !event.currentTarget.contains(event.relatedTarget) && onLeave()}
    >
      {children}
    </div>
  )
}

type ItemProps = {
  icon: ReactNode
  /** Why it can't be used now. It can still be reached, to read that. */
  hint?: string | null
  onClick: () => void
  children: ReactNode
}

function Item({ icon, hint = null, onClick, children }: ItemProps) {
  const disabled = hint !== null
  return (
    <button
      type="button"
      role="menuitem"
      tabIndex={-1}
      aria-disabled={disabled || undefined}
      className={cx('ui-menu-item', disabled && 'ui-menu-item--disabled')}
      onClick={onClick}
    >
      {icon}
      <span>
        {children}
        {disabled && <span className="ui-menu-hint"> {hint}</span>}
      </span>
    </button>
  )
}

type FieldProps = { canSend: boolean; onSend: (wrong: string) => void; onCancel: () => void }

function WrongField({ canSend, onSend, onCancel }: FieldProps) {
  const [wrong, setWrong] = useState('')
  const field = useRef<HTMLTextAreaElement>(null)
  useEffect(() => field.current?.focus(), [])

  return (
    <form
      className="ui-wrong"
      onSubmit={(event) => {
        event.preventDefault()
        if (canSend) onSend(wrong)
      }}
      onKeyDown={(event) => event.key === 'Escape' && !event.nativeEvent.isComposing && onCancel()}
    >
      <Field label="What’s wrong?" hint="You can leave it empty. Errors the UI had are sent along.">
        <textarea
          ref={field}
          className="bx-textarea"
          rows={2}
          maxLength={MAX_WRONG_CHARS}
          placeholder="For example: the button does nothing"
          value={wrong}
          onChange={(event) => setWrong(event.target.value)}
        />
      </Field>
      <div className="ui-wrong-actions">
        <Button size="sm" variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
        <Button size="sm" variant="primary" type="submit" disabled={!canSend}>
          Fix it
        </Button>
      </div>
    </form>
  )
}
