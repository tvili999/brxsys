import { Schema, type DOMOutputSpec, type MarkSpec, type Node, type NodeSpec } from 'prosemirror-model'
import { tableNodes } from 'prosemirror-tables'
import { headingOf, linkedFile, linkedPage, pageUrl, safeHref } from '../links'

/** A link or image by reference, `[text][label]`: what it's written as while its definition is there. */
export type Reference = { identifier: string; label: string; type: 'shortcut' | 'collapsed' | 'full' }
export type LinkAttrs = {
  href: string
  title: string | null
  ref: Reference | null
  /** Written as the bare address. */
  bare: boolean
}
export type Align = 'left' | 'center' | 'right' | null

const numberOf = (value: string | null) => {
  const number = Number.parseInt(value ?? '', 10)
  return number >= 0 && number <= 999_999_999 ? number : 1
}

/** The checkbox a pasted list item starts with, as other editors and GitHub write it. */
function checkedOf(item: HTMLElement): boolean | null {
  if (item.dataset.checked !== undefined) return item.dataset.checked === 'true'
  const box = item.querySelector<HTMLInputElement>(':scope > input[type=checkbox], :scope > :is(p, label) > input[type=checkbox]')
  return box ? box.hasAttribute('checked') : null
}

const heading = (level: number) => ({ tag: `h${level}`, attrs: { level } })

const nodes: Record<string, NodeSpec> = {
  doc: { content: 'block+' },
  paragraph: {
    content: 'inline*',
    group: 'block',
    parseDOM: [{ tag: 'p' }],
    toDOM: () => ['p', 0],
  },
  heading: {
    attrs: { level: { default: 1 } },
    content: 'inline*',
    group: 'block',
    defining: true,
    parseDOM: [1, 2, 3, 4, 5, 6].map(heading),
    toDOM: (node) => [`h${node.attrs.level}`, 0],
  },
  blockquote: {
    content: 'block+',
    group: 'block',
    defining: true,
    parseDOM: [{ tag: 'blockquote' }],
    toDOM: () => ['blockquote', 0],
  },
  bullet_list: {
    /** `marker` is what the source has, null for one made here; `spread` puts blank lines between items. */
    attrs: { marker: { default: null }, spread: { default: false } },
    content: 'list_item+',
    group: 'block list',
    parseDOM: [{ tag: 'ul' }],
    toDOM: () => ['ul', 0],
  },
  ordered_list: {
    /** `same`: every item has the first one's number in the source. */
    attrs: { marker: { default: null }, spread: { default: false }, start: { default: 1 }, same: { default: false } },
    content: 'list_item+',
    group: 'block list',
    parseDOM: [{ tag: 'ol', getAttrs: (dom) => ({ start: numberOf(dom.getAttribute('start')) }) }],
    toDOM: (node) => ['ol', node.attrs.start === 1 ? {} : { start: node.attrs.start }, 0],
  },
  list_item: {
    /** `checked` is null when it isn't a task. */
    attrs: { checked: { default: null }, spread: { default: false } },
    content: 'block+',
    defining: true,
    parseDOM: [{ tag: 'li', getAttrs: (dom) => ({ checked: checkedOf(dom) }) }],
    toDOM: (node) => ['li', node.attrs.checked === null ? {} : { 'data-checked': String(node.attrs.checked) }, 0],
  },
  code_block: {
    /** `meta` is what follows the language on the opening fence. */
    attrs: { lang: { default: '' }, meta: { default: null } },
    content: 'text*',
    marks: '',
    group: 'block',
    code: true,
    defining: true,
    parseDOM: [
      {
        tag: 'pre',
        preserveWhitespace: 'full',
        getAttrs: (dom) => {
          const classes = `${dom.className} ${dom.querySelector('code')?.className ?? ''} ${dom.parentElement?.className ?? ''}`
          return { lang: dom.dataset.lang ?? /(?:language|lang|highlight-source)-([\w+#-]+)/.exec(classes)?.[1] ?? '' }
        },
      },
    ],
    toDOM: (node) => ['pre', node.attrs.lang ? { 'data-lang': node.attrs.lang } : {}, ['code', 0]],
  },
  /** What has no form of its own, kept and edited as its source: raw HTML and link definitions. */
  raw_block: {
    attrs: { kind: { default: 'HTML' } },
    content: 'text*',
    marks: '',
    group: 'block',
    code: true,
    defining: true,
    parseDOM: [{ tag: 'pre[data-raw]', preserveWhitespace: 'full', priority: 60, getAttrs: (dom) => ({ kind: dom.dataset.raw }) }],
    toDOM: (node) => ['pre', { 'data-raw': node.attrs.kind, class: 'wk-raw' }, ['code', 0]],
  },
  horizontal_rule: {
    group: 'block',
    parseDOM: [{ tag: 'hr' }],
    toDOM: () => ['hr'],
  },
  footnote: {
    attrs: { identifier: {}, label: {} },
    content: 'block+',
    group: 'block',
    defining: true,
    isolating: true,
    parseDOM: [{ tag: 'div[data-footnote]', getAttrs: (dom) => ({ identifier: dom.dataset.id, label: dom.dataset.footnote }) }],
    toDOM: (node) => ['div', { 'data-footnote': node.attrs.label, 'data-id': node.attrs.identifier, class: 'wk-footnote' }, 0],
  },
  ...tableNodes({
    tableGroup: 'block',
    cellContent: 'paragraph',
    cellAttributes: {
      align: {
        default: null,
        getFromDOM: (dom) => {
          const align = dom.style.textAlign || dom.getAttribute('align')
          return align === 'left' || align === 'center' || align === 'right' ? align : null
        },
        setDOMAttr: (value, attrs) => {
          if (value) attrs.style = `text-align: ${value}`
        },
      },
    },
  }),
  text: { group: 'inline' },
  hard_break: {
    /** The tag, for one written as HTML (in tables there's no other way). */
    attrs: { html: { default: null } },
    inline: true,
    group: 'inline',
    selectable: false,
    linebreakReplacement: true,
    parseDOM: [{ tag: 'br' }],
    toDOM: () => ['br'],
  },
  image: {
    attrs: { src: {}, alt: { default: '' }, title: { default: null }, ref: { default: null } },
    inline: true,
    group: 'inline',
    draggable: true,
    parseDOM: [
      {
        tag: 'img[src]',
        // A picture of this browser or computer alone. Those within the text are uploaded (see paste.ts).
        getAttrs: (dom) => !/^(blob|file):/i.test(dom.getAttribute('src')!) && ({ src: dom.getAttribute('src'), alt: dom.getAttribute('alt') ?? '', title: dom.getAttribute('title') }),
      },
    ],
    toDOM: ({ attrs: { src, alt, title } }) => ['img', title === null ? { src, alt } : { src, alt, title }],
  },
  /** A tag of raw HTML within text: shown as it's written, never run. */
  raw_inline: {
    attrs: { value: {} },
    inline: true,
    group: 'inline',
    parseDOM: [{ tag: 'code[data-html]', priority: 60, getAttrs: (dom) => ({ value: dom.textContent }) }],
    toDOM: (node) => ['code', { 'data-html': '', class: 'wk-raw-inline', title: 'HTML, kept as it is' }, node.attrs.value],
    leafText: (node) => node.attrs.value,
  },
  footnote_ref: {
    attrs: { identifier: {}, label: {} },
    inline: true,
    group: 'inline',
    parseDOM: [{ tag: 'sup[data-ref]', getAttrs: (dom) => ({ identifier: dom.dataset.ref, label: dom.textContent }) }],
    toDOM: (node) => ['sup', { 'data-ref': node.attrs.identifier, class: 'wk-footnote-ref' }, node.attrs.label],
    leafText: (node) => `[^${node.attrs.label}]`,
  },
}

/** Where a link of the text goes in the shell: a page's own URL, so opening it in a tab works. */
function linkDOM({ href, title }: LinkAttrs): DOMOutputSpec {
  const page = linkedPage(href)
  const kind = page !== null ? ' wk-link--page' : linkedFile(href) !== null ? ' wk-link--file' : ''
  const to = page === null ? safeHref(href) : pageUrl(page, window.location, headingOf(href))
  const attrs: Record<string, string> = {
    'data-href': href,
    class: `wk-link${kind}`,
    rel: 'noreferrer',
  }
  if (to !== null) attrs.href = to
  if (title) attrs.title = title
  return ['a', attrs, 0]
}

const styled = (property: string, matches: (value: string) => boolean) => ({
  style: property,
  getAttrs: (value: string) => (matches(value) ? null : (false as const)),
})

const marks: Record<string, MarkSpec> = {
  link: {
    attrs: { href: {}, title: { default: null }, ref: { default: null }, bare: { default: false } },
    inclusive: false,
    parseDOM: [
      {
        tag: 'a[href]',
        getAttrs: (dom) => {
          const href = dom.dataset.href ?? dom.getAttribute('href') ?? ''
          return safeHref(href) !== null && { href, title: dom.getAttribute('title') }
        },
      },
    ],
    toDOM: (mark) => linkDOM(mark.attrs as LinkAttrs),
  },
  strong: {
    parseDOM: [
      // Google Docs wraps everything it copies in one that isn't bold.
      { tag: 'b', getAttrs: (dom) => (dom.style.fontWeight === 'normal' ? false : null) },
      { tag: 'strong' },
      styled('font-weight', (value) => /^(bold(er)?|[6-9]\d\d)$/.test(value)),
    ],
    toDOM: () => ['strong', 0],
  },
  em: {
    parseDOM: [{ tag: 'i' }, { tag: 'em' }, styled('font-style', (value) => value === 'italic')],
    toDOM: () => ['em', 0],
  },
  strike: {
    parseDOM: [{ tag: 's' }, { tag: 'del' }, { tag: 'strike' }, styled('text-decoration', (value) => value.includes('line-through'))],
    toDOM: () => ['s', 0],
  },
  code: {
    code: true,
    parseDOM: [{ tag: 'code' }],
    toDOM: () => ['code', 0],
  },
  /**
   * On the space a line break of the source is shown as: text wrapped by hand stays wrapped where
   * it was, and reads as one paragraph.
   */
  wrap: {
    inclusive: false,
    parseDOM: [{ tag: 'span[data-wrap]' }],
    toDOM: () => ['span', { 'data-wrap': '' }, 0],
  },
}

export const schema = new Schema({ nodes, marks })

export const isList = (node: Node | null | undefined) =>
  node?.type === schema.nodes.bullet_list || node?.type === schema.nodes.ordered_list
export const isMermaid = (node: Node) => node.type === schema.nodes.code_block && node.attrs.lang.toLowerCase() === 'mermaid'
