import { MermaidBlock } from '@brxsys/ui-kit'
import type { Node } from 'prosemirror-model'
import { TextSelection } from 'prosemirror-state'
import type { EditorView, NodeView, ViewMutationRecord } from 'prosemirror-view'
import { createRoot, type Root } from 'react-dom/client'
import { fileBlob } from '../api'
import { linkedFile } from '../links'
import { openFile } from '../preview'
import { isMermaid, schema } from './schema'

function element<K extends keyof HTMLElementTagNameMap>(tag: K, className = '', props: Record<string, unknown> = {}): HTMLElementTagNameMap[K] {
  const made = document.createElement(tag)
  Object.assign(made, props)
  if (className) made.className = className
  return made
}

type GetPos = () => number | undefined

/** A code block with its language, and for Mermaid the diagram, whose source shows while the cursor is in it. */
class CodeView implements NodeView {
  readonly dom = element('div', 'wk-code')
  readonly contentDOM = element('code')
  private readonly lang = element('input', 'wk-code-lang', { placeholder: 'Language', autocomplete: 'off', spellcheck: false })
  private readonly diagram = element('div', 'wk-diagram', { contentEditable: 'false' })
  private readonly drawing = element('div')
  private root: Root | null = null
  private node: Node

  constructor(node: Node, view: EditorView, getPos: GetPos) {
    this.node = node
    this.lang.setAttribute('aria-label', 'Language of the code')
    this.lang.setAttribute('autocapitalize', 'off')
    this.lang.addEventListener('input', () => {
      const pos = getPos()
      // It ends at a space in the source.
      const lang = this.lang.value.replace(/[\s`]+/g, '')
      if (pos !== undefined) view.dispatch(view.state.tr.setNodeAttribute(pos, 'lang', lang))
    })
    const enter = () => {
      const pos = getPos()
      if (pos === undefined) return
      view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, pos + 1)).scrollIntoView())
      view.focus()
    }
    this.lang.addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' && event.key !== 'Escape') return
      event.preventDefault()
      enter()
    })
    const edit = element('button', 'wk-diagram-edit', { type: 'button', textContent: 'Edit source' })
    edit.addEventListener('click', enter)
    this.diagram.append(edit, this.drawing)
    const bar = element('div', 'wk-code-bar', { contentEditable: 'false' })
    bar.append(this.lang)
    if (!view.editable) {
      this.lang.readOnly = true
      this.lang.placeholder = ''
      edit.remove()
    }
    const pre = element('pre')
    pre.append(this.contentDOM)
    this.dom.append(this.diagram, bar, pre)
    this.show()
  }

  private show() {
    const { node } = this
    if (this.lang.value.trim() !== node.attrs.lang) this.lang.value = node.attrs.lang
    const mermaid = isMermaid(node) && node.textContent.trim() !== ''
    this.dom.classList.toggle('wk-code--diagram', mermaid)
    this.diagram.hidden = !mermaid
    if (mermaid) {
      this.root ??= createRoot(this.drawing)
      this.root.render(<MermaidBlock source={node.textContent} />)
    }
  }

  update(node: Node) {
    if (node.type !== this.node.type) return false
    const changed = !node.eq(this.node)
    this.node = node
    if (changed) this.show()
    return true
  }

  stopEvent(event: Event) {
    return !this.contentDOM.contains(event.target as globalThis.Node)
  }

  ignoreMutation(mutation: ViewMutationRecord) {
    return mutation.type !== 'selection' && !this.contentDOM.contains(mutation.target)
  }

  destroy() {
    // Not while React renders, which is when the page is left.
    const { root } = this
    if (root) setTimeout(() => root.unmount())
  }
}

/**
 * A stored image. Files need the user's token, which an <img> can't send, so it's fetched and shown
 * from a blob URL.
 */
class ImageView implements NodeView {
  readonly dom = element('span', 'wk-image')
  private node: Node
  private gone = false

  constructor(node: Node) {
    this.node = node
    this.dom.addEventListener('dblclick', () => openImage(this.node))
    this.show()
  }

  private show() {
    const { src, alt } = this.node.attrs
    const id = linkedFile(src)
    const missing = (why: string) => this.dom.replaceChildren(element('span', 'wk-missing', { textContent: `${alt || 'image'}${why}` }))
    // Only the wiki's own files: other images would load from anywhere, and tell whoever serves
    // them that someone read the page.
    if (id === null) return missing(' (an image from elsewhere, not loaded)')
    this.dom.replaceChildren(element('span', 'wk-loading'))
    fileBlob(id).then(
      ({ url }) => {
        if (!this.gone && this.node.attrs.src === src) this.dom.replaceChildren(element('img', '', { src: url, alt: this.node.attrs.alt, draggable: false }))
      },
      () => !this.gone && this.node.attrs.src === src && missing(" (couldn't load)"),
    )
  }

  update(node: Node) {
    if (node.type !== this.node.type) return false
    const old = this.node
    this.node = node
    if (node.attrs.src !== old.attrs.src) this.show()
    else {
      const image = this.dom.querySelector('img')
      if (image) image.alt = node.attrs.alt
      else if (node.attrs.alt !== old.attrs.alt) this.show()
    }
    return true
  }

  ignoreMutation() {
    return true
  }

  destroy() {
    this.gone = true
  }
}

/** Opens a stored image in the file viewer. */
export function openImage(node: Node) {
  const id = linkedFile(node.attrs.src)
  if (id === null) return
  void fileBlob(id).then(
    ({ type }) => openFile(id, node.attrs.alt, type),
    () => openFile(id, node.attrs.alt),
  )
}

/** A list's item, a task with its checkbox. */
class ItemView implements NodeView {
  readonly dom = element('li')
  readonly contentDOM: HTMLElement
  private readonly box: HTMLInputElement | null = null
  private node: Node

  constructor(node: Node, view: EditorView, getPos: GetPos) {
    this.node = node
    if (node.attrs.checked === null) {
      this.contentDOM = this.dom
      return
    }
    this.dom.className = 'wk-task'
    this.contentDOM = element('div')
    const box = element('input', '', { type: 'checkbox', checked: node.attrs.checked, contentEditable: 'false', disabled: !view.editable })
    box.addEventListener('change', () => {
      const pos = getPos()
      if (pos !== undefined) view.dispatch(view.state.tr.setNodeAttribute(pos, 'checked', box.checked))
    })
    this.box = box
    this.name()
    this.dom.append(box, this.contentDOM)
  }

  private name() {
    this.box?.setAttribute('aria-label', this.node.firstChild?.textContent || 'Task')
  }

  update(node: Node) {
    if (node.type !== this.node.type || (node.attrs.checked === null) !== (this.box === null)) return false
    this.node = node
    if (this.box) {
      this.box.checked = node.attrs.checked
      this.name()
    }
    return true
  }

  stopEvent(event: Event) {
    return this.box !== null && event.target === this.box
  }

  ignoreMutation(mutation: ViewMutationRecord) {
    return this.box !== null && mutation.type !== 'selection' && !this.contentDOM.contains(mutation.target)
  }
}

/** A wide table scrolls inside the page rather than stretching it. */
class TableView implements NodeView {
  readonly dom = element('div', 'wk-table')
  readonly contentDOM = element('tbody')

  constructor() {
    const table = element('table')
    table.append(this.contentDOM)
    this.dom.append(table)
  }

  update(node: Node) {
    return node.type === schema.nodes.table
  }

  ignoreMutation(mutation: ViewMutationRecord) {
    return mutation.type !== 'selection' && !this.contentDOM.contains(mutation.target)
  }
}

export const nodeViews = {
  code_block: (node: Node, view: EditorView, getPos: GetPos) => new CodeView(node, view, getPos),
  image: (node: Node) => new ImageView(node),
  list_item: (node: Node, view: EditorView, getPos: GetPos) => new ItemView(node, view, getPos),
  table: () => new TableView(),
}
