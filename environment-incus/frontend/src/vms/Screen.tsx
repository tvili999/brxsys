import RFB, { type ClipboardDetail } from '@novnc/novnc'
import { Button, IconButton } from '@brxsys/ui-kit'
import { Clipboard, Keyboard, Maximize, Minimize, ZoomIn, ZoomOut } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState, type ChangeEvent, type KeyboardEvent } from 'react'
import { errorMessage, socketUrl } from '../api'
import { TOUCH_MEDIA, useMedia } from '../media'
import { ClipboardPanel } from './ClipboardPanel'
import { ExtraKeys } from './ExtraKeys'
import { useHiddenBottom } from './keyboard'
import { BACKSPACE, CONTROL, charKeysym, screenKey, type ExtraKey, type KeySym } from './keys'

type State = { state: 'connecting' } | { state: 'connected' } | { state: 'ended'; reason: string }

const MAX_ZOOM = 5
const ZOOM_STEP = 1.5
/** How often, and how far apart, it reconnects by itself after a connection ended: a restart, of
 * the VM or of a container's desktop, takes a few seconds. */
const RETRIES = 10
const RETRY_MS = 2000

/** The two-finger gestures noVNC recognizes, which the page takes for zooming and panning. */
type Gesture = {
  type: 'pinch' | 'twodrag'
  zoom: number
  distance: number
  x: number
  y: number
  scrollLeft: number
  scrollTop: number
}

type GestureDetail = {
  type: string
  clientX: number
  clientY: number
  magnitudeX: number
  magnitudeY: number
}

/** Keys from the keyboard field that aren't text: a hardware keyboard on a tablet sends them. */
const NAMED_KEYS: Record<string, KeySym> = {
  Escape: screenKey('Escape'),
  Tab: screenKey('Tab'),
  ArrowLeft: screenKey('ArrowLeft'),
  ArrowUp: screenKey('ArrowUp'),
  ArrowRight: screenKey('ArrowRight'),
  ArrowDown: screenKey('ArrowDown'),
}

/** The VM's screen: QEMU's display (or a desktop container's desktop) as VNC, which the backend
 * relays on a websocket to noVNC. It's scaled to fit, and takes the keyboard and mouse when clicked.
 * When the connection ends (e.g. a restart), it reconnects by itself for a while before it says so.
 *
 * On phones and touch screens it zooms (pinch, or the buttons) and pans (two fingers) inside its
 * box, and a Keyboard button opens the on-screen keyboard, whose typing goes to the VM.
 *
 * Where the browser has element full screen (not iPhones), a button shows it, toolbar and all, in
 * full screen, scaled to fit: the remote screen keeps its resolution. With `clipboard` (desktop
 * containers: QEMU's VNC has no clipboard without help from the guest) a Clipboard panel trades
 * text with the desktop's clipboard. */
export function Screen({
  name,
  unreachable,
  clipboard = false,
}: {
  name: string
  unreachable: string
  clipboard?: boolean
}) {
  const box = useRef<HTMLDivElement>(null)
  const view = useRef<HTMLDivElement>(null)
  const target = useRef<HTMLDivElement>(null)
  const keys = useRef<HTMLTextAreaElement>(null)
  const rfb = useRef<RFB | null>(null)
  const [state, setState] = useState<State>({ state: 'connecting' })
  const [attempt, setAttempt] = useState(0)
  // How many more times it reconnects by itself: all of them again once it's connected.
  const retries = useRef(RETRIES)
  const touch = useMedia(TOUCH_MEDIA)
  const zoomRef = useRef(1)
  const [zoom, setZoom] = useState(1)
  const [typing, setTyping] = useState(false)
  // What the keyboard field held after the last input, to send only what changed.
  const typed = useRef('')
  const ctrlHeld = useRef(false)
  const [ctrl, setCtrl] = useState(false)
  const hidden = useHiddenBottom(box, touch)
  const [fullscreen, setFullscreen] = useState(false)
  const [clipOpen, setClipOpen] = useState(false)
  // The clipboard panel's text: what was typed there, or what the desktop copied last.
  const [clipText, setClipText] = useState('')

  useEffect(() => {
    let closed = false
    let connected = false
    let retry: number | undefined
    socketUrl(`vms/${name}/screen`).then(
      (url) => {
        if (closed) return
        const client = new RFB(target.current!, url, { wsProtocols: ['binary'] })
        client.scaleViewport = true
        client.background = 'transparent'
        // On touch screens a tap on the screen keeps the keyboard field focused, so typing goes on.
        client.focusOnClick = !window.matchMedia(TOUCH_MEDIA).matches
        client.addEventListener('connect', () => {
          connected = true
          retries.current = RETRIES
          setState({ state: 'connected' })
        })
        if (clipboard) {
          client.addEventListener('clipboard', (event) =>
            setClipText((event as CustomEvent<ClipboardDetail>).detail.text),
          )
        }
        client.addEventListener('disconnect', (event) => {
          if (closed) return
          // It's done with: disconnecting it again (when this effect ends) only complains.
          if (rfb.current === client) rfb.current = null
          if (retries.current > 0) {
            retries.current -= 1
            setState({ state: 'connecting' })
            retry = window.setTimeout(() => setAttempt((count) => count + 1), RETRY_MS)
            return
          }
          const { clean } = (event as CustomEvent<{ clean: boolean }>).detail
          setState({
            state: 'ended',
            reason: !connected ? unreachable : clean ? 'Disconnected.' : "Couldn't reach the screen.",
          })
        })
        rfb.current = client
      },
      (err: unknown) => setState({ state: 'ended', reason: errorMessage(err) }),
    )
    return () => {
      closed = true
      window.clearTimeout(retry)
      rfb.current?.disconnect()
      rfb.current = null
    }
  }, [name, attempt, unreachable, clipboard])

  // Follows full screen, also when the browser leaves it (Esc), and leaves it when the screen goes.
  useEffect(() => {
    const element = box.current
    const changed = () => setFullscreen(element !== null && document.fullscreenElement === element)
    document.addEventListener('fullscreenchange', changed)
    return () => {
      document.removeEventListener('fullscreenchange', changed)
      if (element && document.fullscreenElement === element) document.exitFullscreen().catch(() => {})
    }
  }, [])

  const toggleFullscreen = () => {
    const element = box.current
    if (!element) return
    if (document.fullscreenElement === element) document.exitFullscreen().catch(() => {})
    else element.requestFullscreen().catch(() => {})
  }

  /** Sizes the stage noVNC scales the screen into: the view at 1×, and zoom times the fitted
   * screen beyond that (never smaller than the view, so it stays centred while it fits). */
  const layout = useCallback(() => {
    const scroller = view.current
    const stage = target.current
    if (!scroller || !stage) return
    const factor = zoomRef.current
    const canvas = stage.querySelector('canvas')
    if (factor === 1 || !canvas || !canvas.width || !canvas.height) {
      stage.style.width = ''
      stage.style.height = ''
      return
    }
    const width = scroller.clientWidth
    const height = scroller.clientHeight
    const fit = Math.min(width / canvas.width, height / canvas.height)
    stage.style.width = `${Math.max(width, canvas.width * fit * factor)}px`
    stage.style.height = `${Math.max(height, canvas.height * fit * factor)}px`
  }, [])

  /** Zooms to `next`, keeping the point under (x, y) where it is (the view's centre by default). */
  const zoomTo = useCallback(
    (next: number, x?: number, y?: number) => {
      const scroller = view.current
      if (!scroller) return
      next = Math.min(MAX_ZOOM, Math.max(1, next))
      const previous = zoomRef.current
      if (next === previous) return
      const rect = scroller.getBoundingClientRect()
      const left = (x ?? rect.left + scroller.clientWidth / 2) - rect.left
      const top = (y ?? rect.top + scroller.clientHeight / 2) - rect.top
      const contentX = scroller.scrollLeft + left
      const contentY = scroller.scrollTop + top
      zoomRef.current = next
      layout()
      scroller.scrollLeft = (contentX * next) / previous - left
      scroller.scrollTop = (contentY * next) / previous - top
      setZoom(next)
    },
    [layout],
  )

  // The stage follows the view's size and the remote screen's (noVNC resizes its canvas then).
  useEffect(() => {
    const scroller = view.current!
    const stage = target.current!
    const resized = new ResizeObserver(layout)
    resized.observe(scroller)
    const changed = new MutationObserver(layout)
    changed.observe(stage, { subtree: true, attributes: true, attributeFilter: ['width', 'height'] })
    return () => {
      resized.disconnect()
      changed.disconnect()
    }
  }, [layout])

  // Two fingers zoom and pan the view instead of going to the VM as wheel events. noVNC recognizes
  // the gestures and dispatches them on its canvas; caught on the way down, they never reach it.
  useEffect(() => {
    const scroller = view.current!
    let gesture: Gesture | null = null
    const ours = (event: Event) => {
      const { type } = (event as CustomEvent<GestureDetail>).detail
      return type === 'pinch' || type === 'twodrag'
    }
    const start = (event: Event) => {
      if (!ours(event)) return
      event.stopPropagation()
      const detail = (event as CustomEvent<GestureDetail>).detail
      gesture = {
        type: detail.type as Gesture['type'],
        zoom: zoomRef.current,
        distance: Math.hypot(detail.magnitudeX, detail.magnitudeY),
        x: detail.clientX,
        y: detail.clientY,
        scrollLeft: scroller.scrollLeft,
        scrollTop: scroller.scrollTop,
      }
    }
    const move = (event: Event) => {
      if (!ours(event)) return
      event.stopPropagation()
      const detail = (event as CustomEvent<GestureDetail>).detail
      if (!gesture) return
      if (gesture.type === 'pinch') {
        if (gesture.distance > 0) {
          const distance = Math.hypot(detail.magnitudeX, detail.magnitudeY)
          zoomTo((gesture.zoom * distance) / gesture.distance, gesture.x, gesture.y)
        }
      } else {
        scroller.scrollLeft = gesture.scrollLeft - detail.magnitudeX
        scroller.scrollTop = gesture.scrollTop - detail.magnitudeY
      }
    }
    const end = (event: Event) => {
      if (!ours(event)) return
      event.stopPropagation()
      gesture = null
    }
    scroller.addEventListener('gesturestart', start, true)
    scroller.addEventListener('gesturemove', move, true)
    scroller.addEventListener('gestureend', end, true)
    return () => {
      scroller.removeEventListener('gesturestart', start, true)
      scroller.removeEventListener('gesturemove', move, true)
      scroller.removeEventListener('gestureend', end, true)
    }
  }, [zoomTo])

  /** Presses a key on the VM, with Ctrl when the keys row's Ctrl is on (it's one-shot). */
  const press = (key: KeySym) => {
    const client = rfb.current
    if (!client) return
    const withCtrl = ctrlHeld.current
    ctrlHeld.current = false
    setCtrl(false)
    if (withCtrl) client.sendKey(CONTROL.keysym, CONTROL.code, true)
    client.sendKey(key.keysym, key.code)
    if (withCtrl) client.sendKey(CONTROL.keysym, CONTROL.code, false)
  }

  // On-screen keyboards type through input events (composition, autocorrect), not key events: send
  // the difference from what the field held before, as Backspaces and characters.
  const onInput = (event: ChangeEvent<HTMLTextAreaElement>) => {
    const value = event.target.value
    const before = typed.current
    let same = 0
    while (same < value.length && same < before.length && value[same] === before[same]) same++
    for (let count = before.length - same; count > 0; count--) press(BACKSPACE)
    for (const char of value.slice(same)) {
      const key = charKeysym(char)
      if (key) press(key)
    }
    // Kept short; only the current word matters to the keyboard's suggestions.
    if (value.length > 64 || value.endsWith('\n')) {
      event.target.value = ''
      typed.current = ''
    } else {
      typed.current = value
    }
  }

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return
    const named = NAMED_KEYS[event.key]
    if (named) {
      event.preventDefault()
      press(named)
    } else if (event.key === 'Backspace' && event.currentTarget.value === '') {
      // Nothing in the field to delete, so no input event follows.
      event.preventDefault()
      press(BACKSPACE)
    }
  }

  const toggleKeyboard = () => {
    const field = keys.current
    if (!field) return
    if (document.activeElement === field) field.blur()
    else field.focus({ preventScroll: true })
  }

  const holdCtrl = (held: boolean) => {
    ctrlHeld.current = held
    setCtrl(held)
    keys.current?.focus({ preventScroll: true })
  }

  const extraKey = (key: ExtraKey) => {
    press(screenKey(key))
    keys.current?.focus({ preventScroll: true })
  }

  const connected = state.state === 'connected'

  return (
    <div className="screen" ref={box} style={hidden > 0 ? { paddingBottom: hidden } : undefined}>
      <div className="screen-toolbar">
        {touch && (
          <>
            <IconButton
              size="sm"
              variant="ghost"
              label="Zoom out"
              icon={<ZoomOut />}
              disabled={!connected || zoom <= 1}
              onClick={() => zoomTo(zoom / ZOOM_STEP < 1.1 ? 1 : zoom / ZOOM_STEP)}
            />
            <button
              type="button"
              className="screen-zoom"
              aria-label="Fit the screen"
              title="Fit the screen"
              disabled={!connected || zoom === 1}
              onClick={() => zoomTo(1)}
            >
              {Math.round(zoom * 100)}%
            </button>
            <IconButton
              size="sm"
              variant="ghost"
              label="Zoom in"
              icon={<ZoomIn />}
              disabled={!connected || zoom >= MAX_ZOOM}
              onClick={() => zoomTo(zoom * ZOOM_STEP)}
            />
            <Button
              size="sm"
              variant="ghost"
              icon={<Keyboard />}
              aria-pressed={typing}
              disabled={!connected}
              // Keeps the field focused until the click decides, so the button toggles.
              onPointerDown={(event) => event.preventDefault()}
              onMouseDown={(event) => event.preventDefault()}
              onClick={toggleKeyboard}
            >
              Keyboard
            </Button>
          </>
        )}
        <Button
          size="sm"
          variant="ghost"
          // On touch screens the Keyboard button next to it has the icon.
          icon={touch ? undefined : <Keyboard />}
          disabled={!connected}
          onClick={() => rfb.current?.sendCtrlAltDel()}
        >
          Ctrl+Alt+Del
        </Button>
        {clipboard &&
          (touch ? (
            <IconButton
              size="sm"
              variant="ghost"
              label="Clipboard"
              icon={<Clipboard />}
              aria-expanded={clipOpen}
              onClick={() => setClipOpen((open) => !open)}
            />
          ) : (
            <Button
              size="sm"
              variant="ghost"
              icon={<Clipboard />}
              aria-expanded={clipOpen}
              onClick={() => setClipOpen((open) => !open)}
            >
              Clipboard
            </Button>
          ))}
        {/* Not where the browser has no element full screen (iPhones). */}
        {document.fullscreenEnabled && (
          <IconButton
            size="sm"
            variant="ghost"
            label={fullscreen ? 'Leave full screen' : 'Full screen'}
            icon={fullscreen ? <Minimize /> : <Maximize />}
            onClick={toggleFullscreen}
          />
        )}
        {clipboard && clipOpen && (
          <ClipboardPanel
            text={clipText}
            onText={setClipText}
            onSend={(text) => rfb.current?.clipboardPasteFrom(text)}
            canSend={connected}
            autoFocus={!touch}
            onClose={() => setClipOpen(false)}
          />
        )}
      </div>
      <div className="screen-view" ref={view}>
        {/* noVNC's alone: it puts its canvas in it. */}
        <div className="screen-stage" ref={target} />
      </div>
      {touch && (
        <textarea
          ref={keys}
          className="screen-keys-input"
          aria-label="Type on the VM"
          autoCapitalize="off"
          autoComplete="off"
          autoCorrect="off"
          spellCheck={false}
          rows={1}
          tabIndex={-1}
          onChange={onInput}
          onKeyDown={onKeyDown}
          onFocus={() => setTyping(true)}
          onBlur={(event) => {
            setTyping(false)
            event.target.value = ''
            typed.current = ''
          }}
        />
      )}
      {touch && typing && <ExtraKeys ctrl={ctrl} onCtrl={holdCtrl} onKey={extraKey} />}
      {state.state === 'connecting' && (
        <div className="screen-connecting">
          <span className="bx-spinner" aria-label="Connecting" />
        </div>
      )}
      {state.state === 'ended' && (
        <div className="terminal-ended">
          <span>{state.reason}</span>
          <Button
            size="sm"
            onClick={() => {
              retries.current = RETRIES
              setState({ state: 'connecting' })
              setAttempt((count) => count + 1)
              // A new connection starts at the fitted size.
              zoomRef.current = 1
              setZoom(1)
              layout()
            }}
          >
            Reconnect
          </Button>
        </div>
      )}
    </div>
  )
}
