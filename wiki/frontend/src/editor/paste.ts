import { Fragment, Slice, type Node, type ResolvedPos } from 'prosemirror-model'
import { NodeSelection, Selection, type Transaction } from 'prosemirror-state'
import type { EditorView } from 'prosemirror-view'
import { linkedPage, pageHash } from '../links'
import type { Tree } from '../tree'
import { inOneLine, isMarked, setLink } from './commands'
import { addressHref, parseBlocks, writeFragment } from './markdown'
import { isList, schema } from './schema'

const n = schema.nodes

/** Markdown (or any text) as what a paste puts in: text goes on in the paragraph it's pasted in. */
export function markdownSlice(text: string): Slice {
  if (!/[\r\n]/.test(text)) {
    // The spaces around a few words are part of them, though not of a paragraph.
    const [, before, words, after] = /^(\s*)(.*?)(\s*)$/.exec(text)!
    const [block, ...more] = parseBlocks(words)
    if (!block) return new Slice(text ? Fragment.from(schema.text(text)) : Fragment.empty, 0, 0)
    if (!more.length && block.type === n.paragraph) {
      const space = (spaces: string) => Fragment.from(spaces ? schema.text(spaces) : null)
      return new Slice(space(before).append(block.content).append(space(after)), 0, 0)
    }
  }
  const blocks = parseBlocks(text)
  const open = (node: Node | undefined) => (node?.type === n.paragraph ? 1 : 0)
  return new Slice(Fragment.from(blocks), open(blocks[0]), open(blocks[blocks.length - 1]))
}

/** Tags that say more than how the text looked where it was copied, e.g. a code editor's colours. */
const FORMATTED = /<(h[1-6]|ul|ol|table|strong|b|em|i|s|del|a|blockquote|pre|code|img|hr)[\s>/]/i

const isPlain = (html: string) => !FORMATTED.test(html) && !html.includes('data-pm-slice')
const hasText = (html: string) => new DOMParser().parseFromString(html, 'text/html').body.textContent!.trim() !== ''

/** Takes the images out that are in the pasted text itself, to be uploaded. */
function takeImages(slice: Slice): { slice: Slice; files: File[] } {
  const files: File[] = []
  const strip = (content: Fragment): Fragment => {
    const kept: Node[] = []
    content.forEach((node) => {
      const src = node.type === n.image ? (node.attrs.src as string) : ''
      if (!/^data:/i.test(src)) return void kept.push(node.isLeaf ? node : node.copy(strip(node.content)))
      const [, type, data] = /^data:(image\/[\w.+-]+);base64,(.*)$/is.exec(src) ?? []
      if (!type) return
      try {
        const bytes = Uint8Array.from(atob(data), (char) => char.charCodeAt(0))
        files.push(new File([bytes], node.attrs.alt || `image.${type.slice(6).replace(/\W.*/, '')}`, { type }))
      } catch {
        // Not an image after all.
      }
    })
    return Fragment.from(kept)
  }
  const content = strip(slice.content)
  return files.length ? { slice: new Slice(content, slice.openStart, slice.openEnd), files } : { slice, files }
}

/**
 * Puts blocks at the selection as they are. ProseMirror's own way would make the text of a heading
 * go on in the paragraph it's pasted in.
 */
export function insertSlice(tr: Transaction, slice: Slice) {
  const first = slice.content.firstChild
  tr.deleteSelection()
  const { $from } = tr.selection
  const item = $from.depth > 1 && $from.node(-1).type === n.list_item
  // Text, and items pasted in a list, go on there.
  if (!first || first.isInline || (item && isList(first)) || first.type === n.list_item) return tr.replaceSelection(slice)
  const single = slice.content.childCount === 1 && first.type === n.paragraph
  if ($from.parent.type === n.paragraph && !$from.parent.content.size && !single) {
    // In the place of an empty line.
    tr.replaceWith($from.before(), $from.after(), slice.content)
  } else tr.replace($from.pos, $from.pos, slice)
  // At the end of what was put in.
  let end = 0
  tr.mapping.maps[tr.mapping.maps.length - 1].forEach((_from, _to, _start, stop) => (end = stop))
  return tr.setSelection(Selection.near(tr.doc.resolve(end), -1))
}

export type PasteOptions = {
  tree: () => Tree | null
  upload: (files: File[], at: number) => void
}

export function handlePaste(view: EditorView, event: ClipboardEvent, pasted: Slice, plain: boolean, { tree, upload }: PasteOptions): boolean {
  const data = event.clipboardData
  if (!data) return false
  const { state } = view
  const { $from, from, empty } = state.selection
  const html = data.getData('text/html')
  const text = data.getData('text/plain')
  const files = [...data.files]
  // A copied picture may come with a tag for it, copied text with a picture of it.
  if (files.length && !text.trim() && !(html && hasText(html))) {
    upload(files, from)
    return true
  }
  if ($from.parent.type.spec.code) return false

  const address = text.trim()
  const page = linkedPage(address)
  const title = page === null ? undefined : tree()?.get(page)?.title
  const href = page !== null && title ? pageHash(page) : /^[a-z]+:/i.test(address) ? addressHref(address) : null
  if (href && !plain && !isMarked(state, 'code')) {
    // Over a selection it's where that goes; alone, a page's is its title.
    if (!empty && !(state.selection instanceof NodeSelection)) return setLink(href, address)(state, view.dispatch)
    if (title) return setLink(href, title)(state, view.dispatch)
    const link = schema.text(address, [schema.marks.link.create({ href, bare: true })])
    view.dispatch(state.tr.replaceSelectionWith(link, false).scrollIntoView())
    return true
  }

  // For text, `pasted` isn't what `clipboardTextParser` made of it any more: it's been opened up to
  // fit where it's put, which takes the outer blocks off.
  const formatted = html !== '' && !plain && !(text && isPlain(html))
  let slice = formatted ? pasted : plain ? plainSlice(text, $from) : markdownSlice(text)
  const images = takeImages(slice)
  slice = images.slice
  const tr = state.tr
  const inCell = $from.depth > 1 && ['table_cell', 'table_header'].includes($from.node(-1).type.name)
  // Whole cells go into cells, others into the one with the cursor.
  const table = formatted ? /<t[dhr][\s>]/i.test(html) : slice.content.firstChild?.type === n.table
  if (inCell && !table) tr.replaceSelection(new Slice(inOneLine(slice.content), 0, 0))
  else if (table && inCell) return false
  else insertSlice(tr, slice)
  view.dispatch(tr.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'))
  if (images.files.length) upload(images.files, view.state.selection.to)
  return true
}

/** The text of a copy: Markdown, but a part of a paragraph or of code just as it reads. */
export function copiedText(slice: Slice): string {
  const { content } = slice
  const only = content.childCount === 1 ? content.firstChild! : null
  const partial = slice.openStart > 0 && slice.openEnd > 0
  let inner = only
  while (partial && inner && !inner.isTextblock && inner.childCount === 1) inner = inner.firstChild
  if (inner?.isTextblock && partial) return inner.textBetween(0, inner.content.size, '\n', (node) => (node.type === n.hard_break ? '\n' : (node.type.spec.leafText?.(node) ?? '')))
  if (content.firstChild?.isInline) return content.textBetween(0, content.size, '\n')
  return writeFragment(content)
}

/** Pasted without its formatting: as the text it is, a paragraph for each line. */
export function plainSlice(text: string, $context: ResolvedPos): Slice {
  const marks = $context.marks()
  const lines = text.split(/(?:\r\n?|\n)+/).map((line) => n.paragraph.create(null, line ? schema.text(line, marks) : null))
  return new Slice(Fragment.from(lines), 1, 1)
}

