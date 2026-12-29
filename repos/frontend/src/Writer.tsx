import { Button } from '@brxsys/ui-kit'
import { MessageSquare } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'
import { Markdown } from './Markdown'
import { Switch } from './Switch'
import { useDesk, useDraft } from './useDesk'

type WriterProps = {
  draft: string
  /** What it's about, when that isn't clear from where it is. */
  title?: string
  label: string
  submit: string
  autoFocus: boolean
  onSubmit: () => void
  /** `byKey` with Escape, which is easily pressed by mistake. */
  onCancel: (byKey: boolean) => void
}

function focusEnd(area: HTMLTextAreaElement | null) {
  area?.focus({ preventScroll: true })
  area?.setSelectionRange(area.value.length, area.value.length)
}

/** Where a comment is written, in Markdown with a preview. What's written is kept with each letter. */
export function Writer({ draft: id, title, label, submit, autoFocus, onSubmit, onCancel }: WriterProps) {
  const { drafts, service, me, base, mayComment } = useDesk()
  const draft = useDraft(id)
  const [mode, setMode] = useState<'write' | 'preview'>('write')
  const field = useRef<HTMLTextAreaElement>(null)
  /** Whether the field comes back from the preview. */
  const back = useRef(false)
  const body = draft?.body ?? ''

  // As high as its text. Its highest is in the styles.
  useLayoutEffect(() => {
    const area = field.current
    if (!area) return
    area.style.height = 'auto'
    area.style.height = `${area.scrollHeight + 2}px`
  }, [body, mode])
  useLayoutEffect(() => {
    if (autoFocus) focusEnd(field.current)
  }, [autoFocus, id])
  useLayoutEffect(() => {
    if (mode === 'write' && back.current) focusEnd(field.current)
    back.current = mode === 'preview'
  }, [mode])

  if (!draft) return null
  // Not while it isn't known either: nothing could be sent.
  const ready = mayComment && !!body.trim()
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return
    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && ready) {
      event.preventDefault()
      onSubmit()
    } else if (event.key === 'Escape') {
      // Not also what the comment is in.
      event.stopPropagation()
      onCancel(true)
    }
  }
  return (
    <div className={title ? 'writer writer--titled' : 'writer'} id={`draft:${id}`} onKeyDown={onKeyDown}>
      {title && (
        <strong className="writer-title">
          <MessageSquare aria-hidden />
          {title}
        </strong>
      )}
      <div className="writer-box">
        <Switch
          label="What the text is shown as"
          value={mode}
          options={[
            { value: 'write', label: 'Write' },
            { value: 'preview', label: 'Preview' },
          ]}
          onChange={setMode}
        />
        {mode === 'write' ? (
          <textarea
            ref={field}
            className="writer-field"
            rows={3}
            aria-label={label}
            placeholder="Write in Markdown"
            value={body}
            onChange={(event) => drafts.put({ ...draft, body: event.target.value })}
          />
        ) : (
          <div className="writer-preview">{body.trim() ? <Markdown text={body} base={base} /> : <p className="bx-muted">Nothing is written yet.</p>}</div>
        )}
        {body.trim() && !drafts.keeps(id) && (
          <p className="writer-unkept" role="status">
            This browser doesn’t keep your text. Send it before you leave or reload the page.
          </p>
        )}
        <div className="writer-foot">
          <span className="writer-as">
            Posts to {service}
            {me && ` as ${me}`}
          </span>
          <Button variant="ghost" size="sm" onClick={() => onCancel(false)}>
            Cancel
          </Button>
          <Button variant="primary" size="sm" disabled={!ready} onClick={onSubmit}>
            {submit}
          </Button>
        </div>
      </div>
    </div>
  )
}
