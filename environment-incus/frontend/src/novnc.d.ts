// The part of noVNC's RFB client the app uses; noVNC ships no types.
declare module '@novnc/novnc' {
  export type RfbOptions = {
    shared?: boolean
    credentials?: { username?: string; password?: string; target?: string }
    wsProtocols?: string[]
  }

  /** The `clipboard` event's detail: text the remote side copied. */
  export type ClipboardDetail = { text: string }

  export default class RFB extends EventTarget {
    constructor(target: HTMLElement, url: string | WebSocket, options?: RfbOptions)
    /** Scales the remote screen to fit the target. */
    scaleViewport: boolean
    /** Asks the server to resize its screen to the target. */
    resizeSession: boolean
    background: string
    focusOnClick: boolean
    disconnect(): void
    sendCtrlAltDel(): void
    /** Puts text on the remote clipboard (UTF-8 where the server has the extended clipboard). */
    clipboardPasteFrom(text: string): void
    /** Presses (and releases, when `down` is left out) a key: an X keysym, and the key's
     * KeyboardEvent.code, sent as a scancode to servers that take them (QEMU). */
    sendKey(keysym: number, code: string | null, down?: boolean): void
    focus(options?: FocusOptions): void
  }
}
