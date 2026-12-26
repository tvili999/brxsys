import { cx } from '@brxsys/ui-kit'
import { EditorState, TextSelection } from 'prosemirror-state'
import { EditorView } from 'prosemirror-view'
import { useContext, useEffect, useId, useImperativeHandle, useMemo, useRef, useState, type Ref } from 'react'
import { createPortal } from 'react-dom'
import { MAX_QUOTE, PageText, type Anchor } from '../comments/anchor'
import { pageHash } from '../links'
import { Wiki } from '../wiki'
import { linkBefore, startBelow } from './commands'
import { changeMarks, pickThread, rangesIn, type ThreadKey } from './comments'
import { findPages } from './find'
import { Floating } from './Floating'
import { InsertMenu, TableMenu } from './Insert'
import { Source } from './markdown'
import { openLink } from './open'
import { PageList } from './PageList'
import { copiedText, handlePaste, markdownSlice, plainSlice } from './paste'
import { plugins } from './plugins'
import { schema } from './schema'
import { showHeading } from './showHeading'
import { Toolbar } from './Toolbar'
import { updateTo } from './update'
import { uploadFiles } from './uploads'
import { useComments, type CommentProps } from './useComments'
import { nodeViews } from './views'

export type EditorHandle = {
  focus: () => void
  /** The text a thread is being started on, as it's now or was last; null without one. */
  newAnchor: () => Anchor | null
  /** Ends starting a thread: its text is that of the thread made, if one was. */
  endNew: (thread?: number) => void
}

type Props = {
  /** Null until there's a text to go to. */
  ref?: Ref<EditorHandle | null>
  /** The page's Markdown. */
  value: string
  onChange: (value: string) => void
  /** Adds Markdown to the page, also once this editor is gone. */
  onLate: (markdown: string) => void
  onError: (message: string) => void
  /** Where the page's header has room for the menu of what can be inserted. */
  tools: HTMLElement | null
  /** The heading to go to, a new object each time. */
  target: { heading: string } | null
  comments: CommentProps
}

/** A page being picked: `[[` and what's typed after it. */
type Picking = { from: number; to: number; query: string }

function pickingIn(state: EditorState): Picking | null {
  const { $from, empty } = state.selection
  if (!empty || !$from.parent.inlineContent || $from.parent.type.spec.code) return null
  const query = /\[\[([^[\]]{0,80})$/.exec($from.parent.textBetween(0, $from.parentOffset, null, '\uFFFC'))
  return query && { from: $from.pos - query[0].length, to: $from.pos, query: query[1] }
}

/**
 * The page's text as it looks, edited in place. It's read from Markdown and written back with every
 * change; what isn't changed keeps its source (see markdown.ts).
 */
export default function Editor({ ref, value, onChange, onLate, onError, tools, target, comments }: Props) {
  const wiki = useContext(Wiki)
  const { tree } = wiki
  const mount = useRef<HTMLDivElement>(null)
  const [view, setView] = useState<EditorView | null>(null)
  const [state, setState] = useState<EditorState | null>(null)
  const [focused, setFocused] = useState(false)
  const [linking, setLinking] = useState(false)
  const [pressing, setPressing] = useState(false)
  const [dragOver, setDragOver] = useState(false)
  /** The `[[` whose list was closed with Escape. */
  const [dismissed, setDismissed] = useState<number | null>(null)
  const [active, setActive] = useState(0)
  const root = useRef<HTMLDivElement>(null)
  const list = useId()

  const source = useRef<Source | null>(null)
  /** The Markdown the view shows. */
  const shown = useRef(value)

  const picking = useMemo(() => (state && focused ? pickingIn(state) : null), [state, focused])
  const picker = picking && picking.from !== dismissed ? picking : null
  const pages = picker ? findPages(tree, picker.query) : []

  const open = (href: string, name: string) => openLink(href, name, wiki.open)
  const pick = (page: { id: number; title: string }) => {
    if (!view || !picker) return
    const link = schema.text(page.title, [schema.marks.link.create({ href: pageHash(page.id) })])
    view.dispatch(view.state.tr.replaceWith(picker.from, picker.to, link).scrollIntoView())
    view.focus()
  }
  const add = (files: File[], at: number) => {
    if (view) uploadFiles(view, files, at, { onError, onLate })
  }

  /** Whether the last change of the text was made here. */
  const typed = useRef(false)
  const { through } = useComments(view, state, typed, comments)
  const throughRef = useRef(through)
  throughRef.current = through
  const newAnchor = useRef<Anchor | null>(null)

  /** Starts a thread on the selected text, or goes to the one the cursor is in. */
  const comment = () => {
    if (!view) return
    const { selection } = view.state
    if (selection.empty) {
      const thread = pickThread(view.state, selection.from, comments.active)
      if (thread !== null) comments.onActivate(thread)
      return
    }
    const text = new PageText(view.state.doc)
    const at = text.within(selection)
    if (!at) return
    if (at.to - at.from > MAX_QUOTE) return onError('That’s too much text for one comment. Select less of it.')
    newAnchor.current = text.anchorOf(at)
    changeMarks(view, { set: [['new', text.inDocument(at)]] })
    comments.onStart()
  }

  // What the view calls, as it's now: the view lives longer than a render.
  const latest = useRef({ tree, onChange, open, pick, add, picker, pages, active, tools, comments, comment })
  latest.current = { tree, onChange, open, pick, add, picker, pages, active, tools, comments, comment }

  useImperativeHandle<EditorHandle | null, EditorHandle | null>(
    ref,
    () =>
      view && {
        focus: () => view.focus(),
        newAnchor: () => {
          const text = new PageText(view.state.doc)
          const range = rangesIn(view.state).get('new')
          const at = range && text.within(range)
          return at ? text.anchorOf(at) : newAnchor.current
        },
        endNew: (thread) => {
          const range = rangesIn(view.state).get('new')
          const set: [ThreadKey, typeof range & {}][] = thread !== undefined && range ? [[thread, range]] : []
          changeMarks(view, { set, drop: ['new'] })
          newAnchor.current = null
        },
      },
    [view],
  )

  useEffect(() => {
    source.current = new Source(shown.current)
    const made = new EditorView(mount.current, {
      state: EditorState.create({
        doc: source.current.doc,
        plugins: plugins(() => latest.current.tree, {
          link: () => setLinking(true),
          comment: () => latest.current.comment(),
          toolbar: () => {
            const floating = root.current?.querySelector<HTMLElement>('.wk-floating :is(button, select, input)')
            const control = floating ?? latest.current.tools?.querySelector<HTMLElement>('button')
            control?.focus()
            return !!control
          },
        }),
      }),
      nodeViews,
      attributes: {
        role: 'textbox',
        'aria-multiline': 'true',
        'aria-label': 'Content',
        'aria-description': 'Alt+F10 goes to the toolbar. Escape, then Tab, leaves the text.',
        class: 'wk-markdown',
      },
      dispatchTransaction(tr) {
        const next = made.state.apply(tr)
        made.updateState(next)
        setState(next)
        if (!tr.docChanged) return
        typed.current = !tr.getMeta('shown')
        if (!typed.current) return
        const markdown = source.current!.write(next.doc)
        if (markdown === shown.current) return
        shown.current = markdown
        latest.current.onChange(markdown)
      },
      handleKeyDown(_, event) {
        const { picker, pages, active } = latest.current
        if (!picker || event.isComposing) return false
        if (event.key === 'Escape') setDismissed(picker.from)
        else if ((event.key === 'Enter' || event.key === 'Tab') && pages[active]) latest.current.pick(pages[active])
        else if (event.key === 'ArrowDown' && pages.length) setActive((active + 1) % pages.length)
        else if (event.key === 'ArrowUp' && pages.length) setActive((active + pages.length - 1) % pages.length)
        else return false
        return true
      },
      handleDOMEvents: {
        focus: () => setFocused(true),
        blur(editor, event) {
          // An address typed last reads as a link once it's saved.
          if (!editor.composing && !root.current?.contains(event.relatedTarget as Node | null)) {
            const tr = linkBefore(editor.state.tr, editor.state.selection.to)
            if (tr.docChanged) editor.dispatch(tr)
          }
        },
        mousedown(editor, event) {
          const last = editor.dom.lastElementChild
          if (event.target !== editor.dom || !last || event.clientY <= last.getBoundingClientRect().bottom) return false
          event.preventDefault()
          startBelow(editor)
          return true
        },
        click(editor, event) {
          if (event.button !== 0) return false
          const link = (event.target as Element).closest<HTMLAnchorElement>('a[data-href]')
          if (!link) {
            const { active, onActivate } = latest.current.comments
            // Text was selected, to do something with it.
            if (!editor.state.selection.empty) return false
            const on = (event.target as Element).closest('.wk-commented')
            const at = on ? editor.posAtCoords({ left: event.clientX, top: event.clientY }) : null
            onActivate(at && pickThread(editor.state, at.pos, active))
            return false
          }
          event.preventDefault()
          // Text selected with the mouse, ending on a link.
          if (!editor.state.selection.empty && editor.state.selection instanceof TextSelection) return false
          if (event.metaKey || event.ctrlKey || event.shiftKey) {
            if (link.href) window.open(link.href, '_blank', 'noopener,noreferrer')
          } else latest.current.open(link.dataset.href!, link.textContent ?? '')
          return true
        },
      },
      handlePaste: (editor, event, slice, plain) =>
        handlePaste(editor, event, slice, plain, { tree: () => latest.current.tree, upload: (files, at) => latest.current.add(files, at) }),
      handleDrop(editor, event) {
        setDragOver(false)
        const files = [...(event.dataTransfer?.files ?? [])]
        if (!files.length) return false
        event.preventDefault()
        latest.current.add(files, editor.posAtCoords({ left: event.clientX, top: event.clientY })?.pos ?? editor.state.doc.content.size)
        return true
      },
      clipboardTextParser: (text, $context, plain) => (plain ? plainSlice(text, $context) : markdownSlice(text)),
      clipboardTextSerializer: copiedText,
    })
    setView(made)
    setState(made.state)
    return () => {
      made.destroy()
      setView(null)
      setState(null)
    }
  }, [])

  // The page was changed elsewhere.
  useEffect(() => {
    if (!view || value === shown.current) return
    shown.current = value
    source.current = new Source(value)
    const tr = updateTo(view.state, source.current.doc)
    if (tr.docChanged) throughRef.current(() => view.dispatch(tr.setMeta('shown', true)))
  }, [view, value])

  // Links show the titles, and whether their pages are there.
  useEffect(() => view?.dispatch(view.state.tr.setMeta('tree', true)), [view, tree])

  useEffect(() => (view && target ? showHeading(view, target.heading) : undefined), [view, target])

  useEffect(() => setActive(0), [picker?.query])

  // While text is being selected with the mouse, nothing is in the way.
  useEffect(() => {
    if (!pressing) return
    const done = () => setPressing(false)
    window.addEventListener('pointerup', done)
    window.addEventListener('pointercancel', done)
    return () => {
      window.removeEventListener('pointerup', done)
      window.removeEventListener('pointercancel', done)
    }
  }, [pressing])

  return (
    <div
      ref={root}
      className={cx('wk-editor', dragOver && 'wk-editor--drop')}
      onFocus={() => setFocused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setFocused(false)
      }}
      onDragOver={(event) => {
        if (!event.dataTransfer.types.includes('Files')) return
        event.preventDefault()
        setDragOver(true)
      }}
      onDragLeave={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragOver(false)
      }}
    >
      <div ref={mount} onPointerDown={() => setPressing(true)} />
      {view && state && !pressing && (
        <>
          <Toolbar view={view} state={state} focused={focused && !picker} linking={linking} onLinking={setLinking} onOpen={open} onComment={comment} />
          {picker && (
            <Floating view={view} from={picker.from} to={picker.to} side="below" className="wk-link-form" label="Link to a page">
              <PageList id={list} tree={tree} pages={pages} active={active} onPick={pick} />
            </Floating>
          )}
        </>
      )}
      {view &&
        state &&
        tools &&
        createPortal(
          <>
            <TableMenu view={view} state={state} />
            <InsertMenu view={view} onFiles={(files) => add(files, view.state.selection.to)} />
          </>,
          tools,
        )}
    </div>
  )
}
