import {
  MODAL_CLOSED,
  MODAL_CONTEXT,
  MODAL_ERROR,
  MODAL_ESCAPE_HANDLED,
  MODAL_FRAME_NAME,
  MODAL_OPENED,
  isModalMessage,
  showsPackage,
  type ModalContextAnswer,
  type ModalOpenAnswer,
  type ModalSize,
} from '@brxsys/client'
import { IconButton, afterBackEntries, cx, pushBackEntry, type BackEntry } from '@brxsys/ui-kit'
import { X } from '@brxsys/ui-kit/icons'
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { ApiError } from '../api'
import { useAuth } from '../auth/AuthContext'
import { PackageFrame } from '../components/PackageFrame'
import { checkModalMessage } from './messages'
import { ModalFramesContext, type ModalFrames } from './ModalFramesContext'

/** How many modals may be open at once, so a page can't stack them up without end. */
const MAX_MODALS = 10

type OpenModal = {
  key: number
  /** The open request's id and port: the opener's answers go there. */
  id: string
  port: MessagePort
  /** The frame that asked, and the document in it that did: the modal closes when either goes. */
  opener: HTMLIFrameElement
  openerWindow: Window
  /** What had focus in the opener's document when it asked: focus goes back there. */
  openerFocus: Element | null
  /** The opener's package, as the shell knows the frame. */
  openerPkg: string
  pkg: string
  url: string
  size: ModalSize
  data: unknown
  title: string | null
  height: number | null
  /** Its history entry, so Back closes it (the top one only) rather than leaving the page. */
  entry: BackEntry
}

/** The name of a modal's iframe, which also tells its page it's in a modal (see `getModal`). */
const frameName = (key: number) => `${MODAL_FRAME_NAME}-${key}`

/**
 * Shows the modals that package pages ask for (`openModal` in `@brxsys/client`), each a `<dialog>`
 * with another package's page in a frame. Only the frames the shell itself shows ask: the package
 * page's, and the modals' own (a modal can open another on top), while they show their package.
 * Mounted once around the shell.
 */
export function ModalHost({ children }: { children: ReactNode }) {
  const { authFetch } = useAuth()
  const latestAuthFetch = useRef(authFetch)
  useEffect(() => {
    latestAuthFetch.current = authFetch
  })
  const frames = useRef(new Map<HTMLIFrameElement, string>())
  // The source of truth, changed outside React's updates (the answers go out right away); `modals`
  // is its copy for rendering.
  const stack = useRef<OpenModal[]>([])
  const [modals, setModals] = useState<OpenModal[]>([])
  const nextKey = useRef(1)
  // Where focus goes once the closed modals are gone: the frame that opened the last one closed, and
  // the element in it that had focus when it asked.
  const focusAfter = useRef<{ frame: HTMLIFrameElement; element: Element | null } | null>(null)

  const host = useMemo(() => {
    const update = () => setModals([...stack.current])

    /** Closes the modals `which` picks and every modal opened from them, telling their openers. */
    const closeWhere = (which: (modal: OpenModal) => boolean, result?: unknown) => {
      const closing = new Set(stack.current.filter(which))
      if (closing.size === 0) return
      // Modals opened from a closing modal's frame close too (dismissed), and theirs.
      for (let grew = true; grew; ) {
        grew = false
        for (const modal of stack.current) {
          if (closing.has(modal)) continue
          if ([...closing].some((parent) => modal.opener.name === frameName(parent.key))) {
            closing.add(modal)
            grew = true
          }
        }
      }
      // The lowest one closing is the one that was asked for; focus goes back to its opener.
      const lowest = stack.current.find((modal) => closing.has(modal))!
      const answers = [...closing].reverse().map((modal) => {
        modal.entry.remove()
        const answer: ModalOpenAnswer = { type: MODAL_CLOSED, id: modal.id }
        if (which(modal) && result !== undefined) answer.result = result
        return { port: modal.port, answer }
      })
      // Once their history entries are gone: an opener that changes its URL on the answer (say, a
      // confirmation that opens another page) would have that undone by their `history.back()`.
      afterBackEntries(() => {
        for (const { port, answer } of answers) {
          port.postMessage(answer)
          port.close()
        }
      })
      stack.current = stack.current.filter((modal) => !closing.has(modal))
      focusAfter.current = { frame: lowest.opener, element: lowest.openerFocus }
      update()
    }

    /** Whether `pkg` is installed: a modal of a package that isn't would only show an error page. */
    const packageExists = async (pkg: string): Promise<true | string> => {
      try {
        await latestAuthFetch.current(`/api/packages/${encodeURIComponent(pkg)}`)
        return true
      } catch (err) {
        if (err instanceof ApiError && err.status === 404) return `there is no package ${pkg}`
        return `couldn't check the package ${pkg}: ${err instanceof Error ? err.message : String(err)}`
      }
    }

    const onMessage = async (event: MessageEvent) => {
      if (event.origin !== window.location.origin || !isModalMessage(event.data)) return
      const source = event.source as Window | null
      const iframe = [...frames.current.keys()].find((frame) => frame.contentWindow === source)
      if (!source || !iframe) return
      const pkg = frames.current.get(iframe)!
      const [port] = event.ports as readonly (MessagePort | undefined)[]
      const checked = checkModalMessage(event.data as { type: string }, window.location.origin)
      const refuse = (id: string | null, error: string) => {
        if (!port) return
        const answer: ModalOpenAnswer | ModalContextAnswer =
          event.data.type === MODAL_CONTEXT
            ? { type: MODAL_CONTEXT, id: id ?? '', error }
            : { type: MODAL_ERROR, id: id ?? '', error }
        port.postMessage(answer)
        port.close()
      }
      if (!checked.ok) return refuse(checked.id, checked.error)
      const { message } = checked
      const id = 'id' in message ? message.id : null
      if (!showsPackage(source, pkg)) return refuse(id, `the frame isn't showing ${pkg}`)

      if (message.kind === 'open') {
        if (!port) return
        if (stack.current.length >= MAX_MODALS) return refuse(id, `at most ${MAX_MODALS} modals can be open`)
        let openerFocus: Element | null = null
        try {
          openerFocus = source.document.activeElement
        } catch {
          // Not readable: focus goes back to the frame only.
        }
        const exists = await packageExists(message.pkg)
        if (exists !== true) return refuse(id, exists)
        // The opener may have gone while the shell checked.
        if (frames.current.get(iframe) !== pkg || !showsPackage(source, pkg)) {
          return refuse(id, `the frame isn't showing ${pkg}`)
        }
        if (stack.current.length >= MAX_MODALS) return refuse(id, `at most ${MAX_MODALS} modals can be open`)
        const modal: OpenModal = {
          key: nextKey.current++,
          id: message.id,
          port,
          opener: iframe,
          openerWindow: source,
          openerFocus,
          openerPkg: pkg,
          pkg: message.pkg,
          url: message.url,
          size: message.size,
          data: message.data,
          title: null,
          height: null,
          entry: { remove() {} },
        }
        // The opener's document going (it navigated, or the frame was reloaded) closes its modals.
        source.addEventListener('pagehide', () => closeWhere((open) => open.openerWindow === source), {
          once: true,
        })
        stack.current = [...stack.current, modal]
        // Back closes it, like its × (only the top modal: each has an entry of its own).
        modal.entry = pushBackEntry(() => closeWhere((open) => open.key === modal.key))
        port.postMessage({ type: MODAL_OPENED, id: modal.id } satisfies ModalOpenAnswer)
        update()
        return
      }

      // The rest only from a modal's own frame, about that modal.
      const modal = stack.current.find((open) => frameName(open.key) === iframe.name)
      if (!modal) return refuse(id, "the frame isn't a modal")
      switch (message.kind) {
        case 'context':
          port?.postMessage({
            type: MODAL_CONTEXT,
            id: message.id,
            opener: modal.openerPkg,
            data: modal.data,
          } satisfies ModalContextAnswer)
          port?.close()
          break
        case 'close':
          closeWhere((open) => open === modal, message.result)
          break
        case 'resize':
        case 'title':
          stack.current = stack.current.map((open) =>
            open !== modal
              ? open
              : message.kind === 'resize'
                ? { ...open, height: message.height }
                : { ...open, title: message.title },
          )
          update()
          break
      }
    }

    const frameRegistry: ModalFrames = {
      register(iframe, pkg) {
        frames.current.set(iframe, pkg)
        return () => {
          if (frames.current.get(iframe) !== pkg) return
          frames.current.delete(iframe)
          // The opener frame is gone (the shell navigated away from it): its modals close.
          closeWhere((open) => open.opener === iframe)
        }
      },
    }
    return { onMessage, closeWhere, frameRegistry }
  }, [])

  useLayoutEffect(() => {
    const onMessage = (event: MessageEvent) => void host.onMessage(event)
    window.addEventListener('message', onMessage)
    return () => window.removeEventListener('message', onMessage)
  }, [host])

  // Back to the frame that opened the closed modal, once it's gone (a removed dialog doesn't give
  // focus back by itself), and in it to the control that opened it, as a native dialog would.
  useLayoutEffect(() => {
    const target = focusAfter.current
    focusAfter.current = null
    if (!target?.frame.isConnected) return
    target.frame.focus()
    const element = target.element as HTMLElement | null
    try {
      if (element?.isConnected && element.ownerDocument === target.frame.contentDocument) element.focus?.()
    } catch {
      // The frame moved to a page it can't read.
    }
  }, [modals])

  return (
    <ModalFramesContext.Provider value={host.frameRegistry}>
      {children}
      {modals.map((modal) => (
        <ModalDialog
          key={modal.key}
          modal={modal}
          onDismiss={() => host.closeWhere((open) => open.key === modal.key)}
        />
      ))}
    </ModalFramesContext.Provider>
  )
}

/** One modal: a `<dialog>` with the package page in a frame, and a close button the page can't hide. */
function ModalDialog({ modal, onDismiss }: { modal: OpenModal; onDismiss: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [loaded, setLoaded] = useState(false)
  const { size, height } = modal
  const label = modal.title || modal.pkg
  const closeButton = () => dialog.current?.querySelector<HTMLButtonElement>('.shell-modal-close') ?? null

  useLayoutEffect(() => {
    if (dialog.current?.open) return
    dialog.current?.showModal()
    // Focus on the × rather than the frame, until the page is there: keys pressed in a frame never
    // reach the shell, so Escape in a frame still loading (or one that failed to) would do nothing.
    dialog.current?.querySelector<HTMLButtonElement>('.shell-modal-close')?.focus()
  }, [])

  // Each page the frame shows: focus goes into it if it was still on the ×, and Escape in it closes
  // the modal, unless the page's `getModal()` does that (see `MODAL_ESCAPE_HANDLED`).
  const onDocument = (win: Window) => {
    win.addEventListener('keydown', (event) => {
      if (event.key !== 'Escape' || event.isComposing) return
      if ((win as unknown as Record<string, unknown>)[MODAL_ESCAPE_HANDLED] === true) return
      // Escape closes the page's own dialog or popover first, as `getModal()` has it.
      if (win.document.querySelector('dialog[open], :popover-open')) return
      setTimeout(() => {
        if (!event.defaultPrevented) onDismiss()
      })
    })
    const active = document.activeElement
    if (active === closeButton() || active === dialog.current) {
      dialog.current?.querySelector('iframe')?.focus()
    }
  }

  // Small and medium modals grow to their page's content, up to the viewport (the stylesheet caps it).
  const style =
    height !== null && (size === 'small' || size === 'medium')
      ? ({ '--shell-modal-height': `${height}px` } as CSSProperties)
      : undefined

  return (
    <dialog
      ref={dialog}
      className={cx('shell-modal', `shell-modal--${size}`)}
      aria-label={label}
      style={style}
      // Escape on the shell's document: the browser sends it to the top modal only.
      onCancel={(event) => {
        event.preventDefault()
        onDismiss()
      }}
      // Closed by the browser anyway (e.g. Escape pressed again before the cancel event is allowed).
      onClose={onDismiss}
      onClick={(event) => {
        // The frame and the button cover the box, so a click on the dialog itself is on the backdrop.
        if (size !== 'full' && event.target === event.currentTarget) onDismiss()
      }}
    >
      {!loaded && <span className="bx-spinner shell-modal-spinner" aria-label="Loading" />}
      <PackageFrame
        className="shell-modal-frame"
        pkg={modal.pkg}
        src={modal.url}
        title={label}
        name={frameName(modal.key)}
        onLoadedChange={setLoaded}
        onDocument={onDocument}
      />
      <IconButton
        className="shell-modal-close"
        size="sm"
        label="Close"
        icon={<X />}
        onClick={onDismiss}
      />
    </dialog>
  )
}
