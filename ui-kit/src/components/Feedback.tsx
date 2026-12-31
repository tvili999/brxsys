import { Check, Info, TriangleAlert } from 'lucide-react'
import {
  createContext,
  use,
  useCallback,
  useEffect,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from 'react'
import { useBackToClose } from '../backStack'
import { cx } from '../cx'
import { toneClass, type Tone } from '../tone'
import { IconCircle } from './Badges'

export type ModalProps = {
  open: boolean
  /** Called on Escape, a backdrop click, a close button or Back; the parent decides whether to close. */
  onClose: () => void
  title: ReactNode
  description?: ReactNode
  /** Glyph in a soft circle next to the title, e.g. `<Trash2 />`. */
  icon?: ReactNode
  tone?: Tone
  /** Buttons at the bottom right. */
  actions?: ReactNode
  children?: ReactNode
  className?: string
}

/** A confirmation dialog on top of the page. Built on <dialog>, so focus and Escape come from the browser.
 * While open it has a history entry of its own, so Back closes it rather than leaving the page. */
export function Modal({
  open,
  onClose,
  title,
  description,
  icon,
  tone = 'accent',
  actions,
  children,
  className,
}: ModalProps) {
  const ref = useRef<HTMLDialogElement>(null)
  useBackToClose(open, onClose)

  useEffect(() => {
    const dialog = ref.current
    if (!dialog) return
    if (open && !dialog.open) dialog.showModal()
    if (!open && dialog.open) dialog.close()
  }, [open])

  return (
    <dialog
      ref={ref}
      className={cx('bx-modal', className)}
      onCancel={(event) => {
        // Keep `open` controlled: let the parent close it.
        event.preventDefault()
        onClose()
      }}
      onClose={() => {
        if (open) ref.current?.showModal()
      }}
      onClick={(event) => {
        // The inner wrapper covers the whole box, so a click landing on the <dialog> itself is on the backdrop.
        if (event.target === event.currentTarget) onClose()
      }}
    >
      <div className="bx-modal-inner">
        <div className="bx-modal-header">
          {icon && (
            <IconCircle tone={tone} size={34}>
              {icon}
            </IconCircle>
          )}
          <div className="bx-modal-heading">
            <h2 className="bx-modal-title">{title}</h2>
            {description && <p className="bx-modal-description">{description}</p>}
          </div>
        </div>
        {children && <div className="bx-modal-body">{children}</div>}
        {actions && <div className="bx-modal-actions">{actions}</div>}
      </div>
    </dialog>
  )
}

export type BannerProps = Omit<ComponentProps<'div'>, 'title'> & {
  tone?: Tone
  title: ReactNode
  /** Defaults to an alert triangle; pass `null` for none. */
  icon?: ReactNode
  actions?: ReactNode
}

/** An inline notice, e.g. "reports needs a look". */
export function Banner({ tone = 'rose', title, icon, actions, className, children, ...props }: BannerProps) {
  return (
    <div role="status" className={cx('bx-banner', toneClass(tone), className)} {...props}>
      {icon === undefined ? <TriangleAlert /> : icon}
      <div className="bx-banner-text">
        <span className="bx-banner-title">{title}</span>
        {children && <div className="bx-banner-body">{children}</div>}
      </div>
      {actions}
    </div>
  )
}

export type EmptyStateProps = Omit<ComponentProps<'div'>, 'title'> & {
  icon?: ReactNode
  title: ReactNode
  description?: ReactNode
  action?: ReactNode
}

export function EmptyState({ icon, title, description, action, className, ...props }: EmptyStateProps) {
  return (
    <div className={cx('bx-empty', className)} {...props}>
      {icon && (
        <IconCircle tone="accent" size={44}>
          {icon}
        </IconCircle>
      )}
      <span className="bx-empty-title">{title}</span>
      {description && <span className="bx-empty-description">{description}</span>}
      {action && <div className="bx-empty-action">{action}</div>}
    </div>
  )
}

/** A dark code panel. Wrap parts in `<span className="bx-code-muted">` for the secondary colour. */
export function CodeBlock({ className, ...props }: ComponentProps<'pre'>) {
  return <pre className={cx('bx-code-block', className)} {...props} />
}

/** Inline code. */
export function Code({ className, ...props }: ComponentProps<'code'>) {
  return <code className={cx('bx-code', className)} {...props} />
}

export type ToastOptions = {
  message: ReactNode
  tone?: 'green' | 'rose' | 'blue'
  action?: { label: string; onClick: () => void }
  /** Milliseconds before it disappears. */
  duration?: number
}

type ToastEntry = ToastOptions & { id: number }

const ToastContext = createContext<((toast: ToastOptions) => void) | null>(null)

const TOAST_ICONS = {
  green: <Check />,
  rose: <TriangleAlert />,
  blue: <Info />,
}

/** Renders toasts in the bottom right corner; show them with `useToast()`. */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastEntry[]>([])
  const nextId = useRef(0)

  const dismiss = useCallback((id: number) => {
    setToasts((current) => current.filter((toast) => toast.id !== id))
  }, [])

  const show = useCallback(
    (toast: ToastOptions) => {
      const id = nextId.current++
      setToasts((current) => [...current, { ...toast, id }])
      window.setTimeout(() => dismiss(id), toast.duration ?? 5000)
    },
    [dismiss],
  )

  return (
    <ToastContext value={show}>
      {children}
      <div className="bx-toaster" role="status" aria-live="polite">
        {toasts.map((toast) => {
          const tone = toast.tone ?? 'green'
          return (
            <div key={toast.id} className="bx-toast">
              <IconCircle tone={tone}>{TOAST_ICONS[tone]}</IconCircle>
              <span className="bx-toast-message">{toast.message}</span>
              {toast.action && (
                <button
                  type="button"
                  className="bx-toast-action"
                  onClick={() => {
                    toast.action?.onClick()
                    dismiss(toast.id)
                  }}
                >
                  {toast.action.label}
                </button>
              )}
            </div>
          )
        })}
      </div>
    </ToastContext>
  )
}

/** Returns a function that shows a toast. Needs a `ToastProvider` above. */
export function useToast() {
  const show = use(ToastContext)
  if (!show) throw new Error('useToast must be used inside <ToastProvider>')
  return show
}
