import { cx, IconButton } from '@brxsys/ui-kit'
import { Bold, Code, ExternalLink, Italic, Link2, MessageSquareText, Pencil, Strikethrough, Trash2, Unlink } from '@brxsys/ui-kit/icons'
import type { Command, EditorState } from 'prosemirror-state'
import { NodeSelection, TextSelection } from 'prosemirror-state'
import type { EditorView } from 'prosemirror-view'
import { useContext, useEffect, useId, useRef, useState } from 'react'
import { linkedFile, linkedPage, pageHash, safeHref } from '../links'
import { Wiki } from '../wiki'
import { isMarked, levelOf, linkAt, setLevel, setLink, toggle, unlink } from './commands'
import { findPages, typedAddress } from './find'
import { Floating } from './Floating'
import { PageList } from './PageList'
import { schema } from './schema'
import { openImage } from './views'

const MARKS = [
  { name: 'strong', label: 'Bold', icon: <Bold /> },
  { name: 'em', label: 'Italic', icon: <Italic /> },
  { name: 'strike', label: 'Strikethrough', icon: <Strikethrough /> },
  { name: 'code', label: 'Code', icon: <Code /> },
] as const

/** The arrows move along a toolbar's controls, Escape goes back to the text. */
function onToolbarKey(event: React.KeyboardEvent<HTMLDivElement>, back: () => void) {
  if (event.key === 'Escape') {
    event.preventDefault()
    return back()
  }
  const target = event.target as HTMLElement
  const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0
  if (!step || target.matches('input')) return
  event.preventDefault()
  const controls = [...event.currentTarget.querySelectorAll<HTMLElement>('button, select, input')]
  controls[(controls.indexOf(target) + step + controls.length) % controls.length]?.focus()
}

type Props = {
  view: EditorView
  state: EditorState
  /** Whether the text or this toolbar has the focus. */
  focused: boolean
  /** The address field is open. */
  linking: boolean
  onLinking: (open: boolean) => void
  /** Opens a link of the text. */
  onOpen: (href: string, name: string) => void
  /** Starts a thread on the selected text. */
  onComment: () => void
}

/** What floats by the selection: the text's formatting, a link's address, or an image's actions. */
export function Toolbar({ view, state, focused, linking, onLinking, onOpen, onComment }: Props) {
  const { selection } = state
  const { from, to } = selection
  const link = linkAt(state)
  const back = () => {
    onLinking(false)
    view.focus()
  }
  const run = (command: Command) => {
    command(view.state, view.dispatch, view)
    view.focus()
  }
  // The selection stays in the text while a button is pressed.
  const keep = (event: React.MouseEvent) => {
    if (!(event.target as HTMLElement).closest('input, select')) event.preventDefault()
  }

  if (linking) {
    const at = link ?? { from, to }
    return (
      <Floating view={view} from={at.from} to={at.to} side="below" className="wk-link-form" label="Link">
        <LinkForm
          href={link?.attrs.href ?? ''}
          linked={link !== null}
          onCancel={back}
          onPick={(href, title) => {
            onLinking(false)
            run(setLink(href, title))
          }}
          onRemove={() => {
            onLinking(false)
            run(unlink)
          }}
        />
      </Floating>
    )
  }
  if (!focused) return null

  if (selection instanceof NodeSelection && selection.node.type === schema.nodes.image) {
    const { node } = selection
    return (
      <Floating view={view} from={from} to={to} side="above" className="wk-toolbar" label="Image" role="toolbar" onKeyDown={(event) => onToolbarKey(event, back)}>
        {linkedFile(node.attrs.src) !== null && <IconButton size="sm" variant="ghost" label="Open the image" icon={<ExternalLink />} onMouseDown={keep} onClick={() => openImage(node)} />}
        <input
          className="wk-alt"
          value={node.attrs.alt}
          placeholder="Description"
          aria-label="Description of the image"
          onChange={(event) => {
            const tr = view.state.tr.setNodeAttribute(from, 'alt', event.target.value)
            view.dispatch(tr.setSelection(NodeSelection.create(tr.doc, from)))
          }}
          onKeyDown={(event) => event.key === 'Enter' && back()}
        />
        <IconButton size="sm" variant="ghost" label="Remove the image" icon={<Trash2 />} onMouseDown={keep} onClick={() => run((s, dispatch) => (dispatch?.(s.tr.deleteSelection()), true))} />
      </Floating>
    )
  }

  if (selection.empty && link) {
    const name = state.doc.textBetween(link.from, link.to)
    return (
      <Floating view={view} from={link.from} to={link.to} side="below" className="wk-toolbar" label="Link" role="toolbar" onKeyDown={(event) => onToolbarKey(event, back)}>
        {safeHref(link.attrs.href) !== null && (
          <button type="button" className="wk-address" title="Open the link" onMouseDown={keep} onClick={() => onOpen(link.attrs.href, name)}>
            <ExternalLink aria-hidden />
            <Address href={link.attrs.href} />
          </button>
        )}
        <IconButton size="sm" variant="ghost" label="Change the link" icon={<Pencil />} onMouseDown={keep} onClick={() => onLinking(true)} />
        <IconButton size="sm" variant="ghost" label="Remove the link" icon={<Unlink />} onMouseDown={keep} onClick={() => run(unlink)} />
      </Floating>
    )
  }

  const inCode = selection.$from.parent.type.spec.code
  if (selection.empty || (selection instanceof TextSelection && !state.doc.textBetween(from, to, ' ', '.').trim()) || selection instanceof NodeSelection) return null
  const comment = (
    <button type="button" className="wk-comment-button" title="Comment (Ctrl/Cmd+Alt+M)" aria-label="Comment" onMouseDown={keep} onClick={onComment}>
      <MessageSquareText aria-hidden />
      <span>Comment</span>
    </button>
  )
  // Code has no formatting.
  if (inCode) {
    return (
      <Floating view={view} from={from} to={to} side="above" className="wk-toolbar" label="Formatting" role="toolbar" onKeyDown={(event) => onToolbarKey(event, back)}>
        {comment}
      </Floating>
    )
  }
  const level = levelOf(state)
  return (
    <Floating view={view} from={from} to={to} side="above" className="wk-toolbar" label="Formatting" role="toolbar" onKeyDown={(event) => onToolbarKey(event, back)}>
      <select
        aria-label="Text style"
        value={level ?? ''}
        onChange={(event) => run(setLevel(Number(event.target.value)))}
      >
        {level === null && <option value="">Mixed</option>}
        <option value={0}>Text</option>
        {[1, 2, 3, 4, 5, 6].map((heading) => (
          <option key={heading} value={heading}>
            Heading {heading}
          </option>
        ))}
      </select>
      <span className="wk-toolbar-line" aria-hidden />
      {MARKS.map(({ name, label, icon }) => {
        const pressed = isMarked(state, name)
        return (
          <IconButton
            key={name}
            size="sm"
            variant="ghost"
            label={label}
            icon={icon}
            aria-pressed={pressed}
            className={cx(pressed && 'wk-pressed')}
            onMouseDown={keep}
            onClick={(event) => {
              toggle[name](view.state, view.dispatch)
              // From the keyboard, the next one can be pressed too.
              if (event.detail) view.focus()
            }}
          />
        )
      })}
      <IconButton size="sm" variant="ghost" label="Link" icon={<Link2 />} aria-pressed={link !== null} className={cx(link && 'wk-pressed')} onMouseDown={keep} onClick={() => onLinking(true)} />
      <span className="wk-toolbar-line" aria-hidden />
      {comment}
    </Floating>
  )
}

/** Where a link goes, a page by its title. */
function Address({ href }: { href: string }) {
  const { tree } = useContext(Wiki)
  const page = linkedPage(href)
  if (page === null) return <span>{linkedFile(href) === null ? href.replace(/^https?:\/\//, '') : 'File'}</span>
  return <span>{tree?.get(page)?.title ?? 'A deleted page'}</span>
}

type FormProps = {
  href: string
  linked: boolean
  onCancel: () => void
  onPick: (href: string, title: string) => void
  onRemove: () => void
}

/** One field for an address or a page's title. */
function LinkForm({ href, linked, onCancel, onPick, onRemove }: FormProps) {
  const { tree } = useContext(Wiki)
  const page = linkedPage(href)
  const [text, setText] = useState(page === null ? href : (tree?.get(page)?.title ?? href))
  const [active, setActive] = useState(0)
  const field = useRef<HTMLInputElement>(null)
  const list = useId()
  // As it was opened, the address isn't something to find pages by.
  const [typed, setTyped] = useState(false)
  const address = typedAddress(text)
  const pages = address === null && (typed || !text) ? findPages(tree, text) : []

  useEffect(() => {
    field.current?.focus({ preventScroll: true })
    field.current?.select()
  }, [])

  const submit = () => {
    if (!typed && text) return onCancel()
    const picked = pages[active]
    if (address) {
      const to = linkedPage(address)
      onPick(to === null ? address : pageHash(to), (to !== null && tree?.get(to)?.title) || text.trim())
    } else if (picked) onPick(pageHash(picked.id), picked.title)
  }

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault()
        submit()
      }}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault()
          event.stopPropagation()
          onCancel()
        }
      }}
      onBlur={(event) => {
        if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) onCancel()
      }}
    >
      <div className="wk-link-field">
        <input
          ref={field}
          value={text}
          placeholder="Paste an address or find a page"
          aria-label="Address or page title"
          role="combobox"
          aria-expanded={pages.length > 0}
          aria-controls={list}
          aria-activedescendant={pages.length ? `${list}-${active}` : undefined}
          autoComplete="off"
          autoCapitalize="off"
          enterKeyHint="done"
          onChange={(event) => {
            setText(event.target.value)
            setTyped(true)
            setActive(0)
          }}
          onKeyDown={(event) => {
            const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0
            if (!step || !pages.length) return
            event.preventDefault()
            setActive((active + step + pages.length) % pages.length)
          }}
        />
        {linked && <IconButton size="sm" variant="ghost" label="Remove the link" icon={<Unlink />} onClick={onRemove} />}
      </div>
      {address === null && (typed || !text) && <PageList id={list} tree={tree} pages={pages} active={active} onPick={(picked) => onPick(pageHash(picked.id), picked.title)} />}
    </form>
  )
}
