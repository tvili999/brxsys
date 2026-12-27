import { EditorState } from 'prosemirror-state'
import { Decoration, DecorationSet, EditorView } from 'prosemirror-view'
import { useContext, useEffect, useMemo, useRef } from 'react'
import { openLink } from '../editor/open'
import { pageLinks } from '../editor/plugins'
import { nodeViews } from '../editor/views'
import { Wiki } from '../wiki'
import { compare, compareTitles, type Compared } from './changes'

type Text = { title: string; content: string }
type Props = {
  /** The page before the change; null when the change made it. */
  before: Text | null
  after: Text
}

const TAG = { removed: 'del', added: 'ins' } as const

function decorate({ doc, ranges }: Compared): DecorationSet {
  return DecorationSet.create(
    doc,
    ranges.flatMap(({ from, to, change, whole }) => {
      const text = Decoration.inline(from, to, { nodeName: TAG[change], class: whole ? 'wk-whole' : `wk-${change}` })
      return whole ? [Decoration.node(from, to, { class: `wk-block wk-block--${change}` }), text] : [text]
    }),
  )
}

/** A page as it was after a change, with what the change added and removed marked on it. */
export default function Compare({ before, after }: Props) {
  const wiki = useContext(Wiki)
  const mount = useRef<HTMLDivElement>(null)
  const view = useRef<EditorView | null>(null)
  const latest = useRef(wiki)
  latest.current = wiki

  const title = useMemo(() => (before ? compareTitles(before.title, after.title) : [{ text: after.title, change: null }]), [before, after])
  const compared = useMemo(() => compare(before?.content ?? '', after.content), [before, after])
  const unseen = before !== null && before.content !== after.content && !compared.ranges.length

  useEffect(() => {
    const marked = decorate(compared)
    const made = new EditorView(mount.current, {
      state: EditorState.create({ doc: compared.doc, plugins: [pageLinks(() => latest.current.tree)] }),
      editable: () => false,
      decorations: () => marked,
      nodeViews,
      attributes: { class: 'wk-markdown' },
      handleDOMEvents: {
        click(_, event) {
          const link = (event.target as Element).closest<HTMLAnchorElement>('a[data-href]')
          if (!link || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return false
          event.preventDefault()
          openLink(link.dataset.href!, link.textContent ?? '', latest.current.open)
          return true
        },
      },
    })
    view.current = made
    return () => {
      made.destroy()
      view.current = null
    }
  }, [compared])

  // Links show the titles, and whether their pages are there.
  useEffect(() => view.current?.dispatch(view.current.state.tr.setMeta('tree', true)), [wiki.tree])

  return (
    <>
      <h1 className="wk-title">
        {title.map(({ text, change }, index) => {
          if (!change) return text
          const Tag = TAG[change]
          return (
            <Tag key={index} className={`wk-${change}`}>
              {text}
            </Tag>
          )
        })}
      </h1>
      {unseen && <p className="wk-change-note">Nothing that shows was changed in the text, only how its Markdown is written.</p>}
      <div className="wk-compared" ref={mount} />
    </>
  )
}
