import { Button, Textarea } from '@brxsys/ui-kit'
import { Check, Copy, Send } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'

/** How long "Copied" or "Sent" shows on its button. */
const DONE_MS = 1500

type Done = 'copied' | 'sent' | 'failed' | null

/** Puts text on the browser's clipboard: the Clipboard API, or where it's missing or refused (a
 * page served over http, a frame it isn't allowed in) the field's selection copied the old way. */
async function copyText(text: string, field: HTMLTextAreaElement | null): Promise<boolean> {
  try {
    if (navigator.clipboard) {
      await navigator.clipboard.writeText(text)
      return true
    }
  } catch {
    // Falls back to the selection below.
  }
  if (!field) return false
  field.focus({ preventScroll: true })
  field.select()
  try {
    return document.execCommand('copy')
  } catch {
    return false
  }
}

/** The screen's clipboard, between the browser and a desktop container's desktop: text typed or
 * pasted in its field is sent to the desktop's clipboard, and what's copied on the desktop shows up
 * in the field (`text` follows both), to copy it here. It never reads the browser's clipboard by
 * itself, which would need a permission. Typing in it stays in it: noVNC only takes the keys its
 * own canvas gets. */
export function ClipboardPanel({
  text,
  onText,
  onSend,
  canSend,
  autoFocus,
  onClose,
}: {
  text: string
  onText: (text: string) => void
  onSend: (text: string) => void
  /** Whether the screen is connected, so sending goes somewhere. */
  canSend: boolean
  autoFocus: boolean
  onClose: () => void
}) {
  const field = useRef<HTMLTextAreaElement>(null)
  const [done, setDone] = useState<Done>(null)
  const timer = useRef<number | undefined>(undefined)

  useEffect(() => () => window.clearTimeout(timer.current), [])

  const show = (what: Done) => {
    window.clearTimeout(timer.current)
    setDone(what)
    timer.current = window.setTimeout(() => setDone(null), what === 'failed' ? DONE_MS * 3 : DONE_MS)
  }

  const copy = async () => show((await copyText(text, field.current)) ? 'copied' : 'failed')

  const send = () => {
    onSend(text)
    show('sent')
  }

  return (
    <div className="screen-clipboard" role="group" aria-label="Clipboard">
      <Textarea
        ref={field}
        className="screen-clipboard-text"
        aria-label="Clipboard text"
        placeholder="Type or paste text to send to the desktop. Text copied on the desktop shows up here."
        rows={4}
        value={text}
        autoFocus={autoFocus}
        onChange={(event) => onText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.preventDefault()
            onClose()
          } else if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && canSend && text) {
            event.preventDefault()
            send()
          }
        }}
      />
      {done === 'failed' && (
        <p className="screen-clipboard-note" role="status">
          Couldn't copy it: select the text and copy it.
        </p>
      )}
      <div className="screen-clipboard-actions">
        <Button
          size="sm"
          variant="ghost"
          icon={done === 'copied' ? <Check /> : <Copy />}
          disabled={!text}
          onClick={copy}
        >
          {done === 'copied' ? 'Copied' : 'Copy'}
        </Button>
        <Button
          size="sm"
          icon={done === 'sent' ? <Check /> : <Send />}
          disabled={!canSend || !text}
          onClick={send}
        >
          {done === 'sent' ? 'Sent' : 'Send to the desktop'}
        </Button>
      </div>
    </div>
  )
}
