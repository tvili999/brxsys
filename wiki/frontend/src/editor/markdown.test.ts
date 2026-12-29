import { Mark, type Node } from 'prosemirror-model'
import { EditorState } from 'prosemirror-state'
import { describe, expect, it } from 'vitest'
import { Source, writeFragment } from './markdown'
import { schema } from './schema'

/** A page's Markdown written wholly anew, as if every block had been edited. */
const rewrite = (markdown: string) => new Source('').write(new Source(markdown).doc)

/** Replaces `find` in the page by `by`, as typing over it does. */
function edit(markdown: string, find: string, by: string) {
  const source = new Source(markdown)
  let state = EditorState.create({ doc: source.doc })
  let at = -1
  state.doc.descendants((node, pos) => {
    if (at < 0 && node.isText && node.text!.includes(find)) at = pos + node.text!.indexOf(find)
  })
  if (at < 0) throw new Error(`no “${find}”`)
  state = state.apply(by ? state.tr.insertText(by, at, at + find.length) : state.tr.delete(at, at + find.length))
  return { source, state, markdown: source.write(state.doc) }
}

/** One of everything, some of it written in ways the editor wouldn't. */
const SAMPLES: Record<string, string> = {
  headings: '# One\n\n## Two\n\n### Three\n\n#### Four\n\n##### Five\n\n###### Six\n\nSetext\n======\n\nSmaller\n---\n\n## Closed ##\n\n#',
  marks: '**bold** __bold__ *it* _it_ ~~gone~~ `code` ***both*** **bold *nested* more** *it **nested*** ``a ` b``',
  'marks in words': 'un*frigging*believable and snake_case_name, 2 * 3 * 4, a_ _b, **bold**text',
  escapes: '\\*not it\\* \\# no \\[no](x) \\`no\\` 1\\. &amp; &copy; <notatag \\<b>',
  'escapes at the start': '\\# no heading\n\n\\- no item\n\n1\\. no item\n\n\\> no quote\n\n\\| no table |',
  breaks: 'one\\\ntwo  \nthree\nwrapped by hand\nand again',
  'bullet lists': '* a\n* b\n    * c\n        * d\n* e',
  'loose lists': '- a\n\n- b\n\n  second paragraph\n\n- c',
  'numbered lists': '3. c\n4. d\n   1) x\n   2) y\n5. e',
  'lists numbered alike': '1. a\n1. b\n1. c',
  'lists after each other': '- a\n- b\n\n* c\n* d\n\n1. e\n\n1) f',
  tasks: '- [ ] todo\n- [x] done\n  - [ ] nested **bold**\n- no task',
  'blocks in lists': '1. a\n\n   ```sh\n   ls -la\n   ```\n\n   > quote\n2. b\n\n   | x | y |\n   |---|---|\n   | 1 | 2 |',
  'empty items': '- a\n-\n- c',
  quotes: '> a\n> b\n>\n> > nested\n>\n> - list\n\n>lazy\nend',
  code: '```ts\nconst a = `b`\n\n  indented\n```\n\n~~~\ntildes ```\n~~~\n\n````md title="x"\n```js\n```\n````\n\n    indented\n\n        more',
  mermaid: '```mermaid\ngraph TD\n  A["x"] --> B\n```',
  tables: '| Left | Center | Right | None |\n|:-----|:------:|------:|------|\n| a | **b** | `c\\|d` | e\\|f |\n| 1<br>2 | | [l](u) |\n\na | b\n--|--\n1 | 2',
  links:
    '[text](https://example.com "Title") [**bold** link](#/page/12) <https://example.com/a> https://example.com/b_c?d=e. www.example.com me@example.com [](empty) [a](<b c>) [paren](a\\)b)',
  references: '[full][Ref] [ref][] [ref] ![image][ref]\n\n[ref]: https://example.com "T"\n[unused]: <x y>',
  images: '![alt](api/files/3) ![](https://example.com/a.png "title") [![in a link](api/files/4)](#/page/2)',
  dividers: '---\n\n***\n\n_ _ _',
  footnotes: 'Text[^1] and[^note].\n\n[^1]: One.\n\n[^note]: Two\n\n    with more.',
  html: '<div class="x">\n<script>alert(1)</script>\n</div>\n\nPress <kbd>Ctrl</kbd><br/>now <!-- a comment -->\n\n<details>\n<summary>S</summary>\n\nInside\n\n</details>\n\n<!--\n\nopen\n\n-->',
  'odd spacing': '\n\n#  Title\ntext right after\n\n\n\n- list\nlazy\n***\n   indented three\n\n',
  'front matter': '---\ntitle: x\ntags: [a, b]\n---\n\nText',
  unicode: 'Árvíztűrő **tükörfúrógép**, 日本語**太字**です 👩‍👩‍👧 \u00a0 nbsp',
}
const ALL = Object.values(SAMPLES).join('\n\n')

describe('every element', () => {
  for (const [name, markdown] of Object.entries(SAMPLES)) {
    it(`opens and stays as it is: ${name}`, () => {
      const source = new Source(markdown)
      source.doc.check()
      expect(source.write(source.doc)).toBe(markdown)
    })

    it(`is the same when it’s written anew: ${name}`, () => {
      const once = rewrite(markdown)
      expect(new Source(rewrite(once)).doc.toString()).toBe(new Source(once).doc.toString())
      expect(rewrite(once)).toBe(once)
      expect(new Source(once).doc.textContent).toBe(new Source(markdown).doc.textContent)
    })
  }

  it('writes them this way', () => {
    expect(Object.fromEntries(Object.entries(SAMPLES).map(([name, markdown]) => [name, rewrite(markdown)]))).toMatchSnapshot()
  })

  it('keeps line ends, a byte order mark, and nothing at all', () => {
    for (const markdown of ['', '\n', ' \n\n', '\uFEFF# a\n\nb\n', ALL.replace(/\n/g, '\r\n')]) {
      const source = new Source(markdown)
      expect(source.write(source.doc)).toBe(markdown)
    }
    expect(edit('\uFEFF# a\r\n\r\n```\r\nx\r\ny\r\n```\r\n\r\nb\r\n', 'x', 'z').markdown).toBe('\uFEFF# a\r\n\r\n```\r\nz\r\ny\r\n```\r\n\r\nb\r\n')
  })
})

describe('an edit', () => {
  it('changes only its own paragraph', () => {
    const page = `Before it.\n\n${ALL}\n\nThe last_one here`
    expect(edit(page, 'Before', 'Right before').markdown).toBe(page.replace('Before', 'Right before'))
    expect(edit(page, 'last_one', 'very last_one').markdown).toBe(page.replace('last_one', 'very last_one'))
  })

  it('that’s undone gives back the source', () => {
    const { source, state } = edit(SAMPLES['odd spacing'], 'Title', 'Other')
    const back = state.apply(state.tr.insertText('Title', 1, 6))
    expect(source.write(back.doc)).toBe(SAMPLES['odd spacing'])
  })

  it('keeps the other items of a list, and the rows of a table', () => {
    const list = '*   a _x_\n*   b\n\n    - c\n*   d __y__'
    expect(edit(list, 'b', 'B').markdown).toBe('*   a _x_\n* B\n\n  - c\n*   d __y__')
    expect(edit('1. a\n1. b __x__\n1. c', 'a', 'z').markdown).toBe('1. z\n1. b __x__\n1. c')
    const table = '| a    | b |\n|:-----|---|\n| 1    | __2__ |\n| long | 4 |'
    expect(edit(table, '4', '5').markdown).toBe('| a    | b |\n|:-----|---|\n| 1    | __2__ |\n| long | 5 |')
  })

  it('numbers the items after a new one', () => {
    const source = new Source('1. a __x__\n2. b __x__\n9. c')
    const item = schema.nodes.list_item.create(null, schema.nodes.paragraph.create(null, schema.text('new')))
    const state = EditorState.create({ doc: source.doc })
    expect(source.write(state.apply(state.tr.insert(1, item)).doc)).toBe('1. new\n2. a __x__\n3. b __x__\n4. c')
  })

  it('keeps the page’s way of writing', () => {
    expect(edit('_a_ and __b__\n\n+ x\n+ y', ' and', ' or').markdown).toBe('_a_ or __b__\n\n+ x\n+ y')
    expect(edit('see https://example.com/a_b, http://localhost:80/x, snake_case and me@example.com', 'see', 'at').markdown).toBe(
      'at https://example.com/a_b, http://localhost:80/x, snake_case and me@example.com',
    )
    expect(edit('wrapped\nby hand', 'by', 'with a').markdown).toBe('wrapped\nwith a hand')
    expect(edit(SAMPLES.references, 'ul', 'oo').markdown).toBe(SAMPLES.references.replace('full', 'fool'))
  })
})

it('ends an address before what would become part of it', () => {
  const address = (after: string) => rewrite(`<https://example.com/a>${after}`)
  expect(address('\\\nb')).toBe('<https://example.com/a>\\\nb')
  expect(edit('a https://example.com/a', 'a ', '\\').markdown).toBe('\\\\<https://example.com/a>')
  expect(address('**b**')).toBe('<https://example.com/a>**b**')
  expect(edit('a https://example.com/a b', ' b', '`').markdown).toBe('a <https://example.com/a>\\`')
})

it('writes out a link whose definition was removed', () => {
  const source = new Source('see [this][x]\n\n[x]: https://example.com\n')
  expect(source.write(source.doc.copy(source.doc.content.cut(0, source.doc.child(0).nodeSize)))).toBe('see [this](https://example.com)\n')
})

describe('blocks that would run into each other', () => {
  const { nodes } = schema
  const p = (text: string) => nodes.paragraph.create(null, text ? schema.text(text) : null)
  const ul = (...texts: string[]) => nodes.bullet_list.create(null, texts.map((text) => nodes.list_item.create(null, p(text))))

  it('are kept apart after an open fence or comment', () => {
    for (const markdown of ['```js\ncode', '<!-- open']) {
      const source = new Source(markdown)
      const { doc } = new Source(source.write(source.doc.copy(source.doc.content.addToEnd(p('after')))))
      expect(doc.childCount).toBe(2)
      expect(doc.lastChild!.eq(p('after'))).toBe(true)
    }
  })

  it('are kept apart as lists', () => {
    const source = new Source('- a\n\nbetween\n\n- b')
    const doc = source.doc.copy(source.doc.content.cut(0, source.doc.child(0).nodeSize).append(source.doc.content.cut(source.doc.child(0).nodeSize + source.doc.child(1).nodeSize)))
    const markdown = source.write(doc)
    expect(markdown).toBe('- a\n\n* b')
    expect(new Source(markdown).doc.childCount).toBe(2)
  })

  it('are kept apart within an item', () => {
    const inItem = [
      [p('a'), ul('')],
      [p('a'), nodes.ordered_list.create({ start: 3 }, nodes.list_item.create(null, p('b')))],
      [p('a'), nodes.horizontal_rule.create()],
      [nodes.blockquote.create(null, p('q')), p('b')],
      [ul('x'), p('b')],
      [nodes.raw_block.create(null, schema.text('<div>')), p('b')],
      [p('a'), nodes.raw_block.create(null, schema.text('<x-y>'))],
      [nodes.horizontal_rule.create()],
      [ul('')],
    ]
    for (const blocks of inItem) {
      const doc = nodes.doc.create(null, nodes.bullet_list.create(null, nodes.list_item.create(null, blocks)))
      const markdown = new Source('').write(doc)
      const item = new Source(markdown).doc.firstChild!.firstChild!
      expect(item.type.name, markdown).toBe('list_item')
      expect(item.content.toString(), markdown).toBe(doc.firstChild!.firstChild!.content.toString())
    }
  })
})

it('leaves out what can’t be seen: empty lines, and spaces at the ends', () => {
  const { nodes, marks } = schema
  const doc = nodes.doc.create(null, [
    nodes.paragraph.create(null, [schema.text('bold ', [marks.strong.create()]), schema.text('text ')]),
    nodes.paragraph.create(),
    nodes.paragraph.create(null, [schema.text('a'), nodes.hard_break.create()]),
    nodes.paragraph.create(),
  ])
  expect(new Source('').write(doc)).toBe('**bold** text\n\na')
})

it('writes a selection as Markdown', () => {
  const { doc } = new Source('1. a\n2. **b**\n\n| x |\n|---|\n| y |')
  expect(writeFragment(doc.content)).toBe('1. a\n2. **b**\n\n| x |\n| --- |\n| y |')
  expect(writeFragment(doc.firstChild!.content)).toBe('- a\n- **b**')
  expect(writeFragment(doc.child(1).content)).toBe('| x |\n| --- |\n| y |')
})

// Thousands of documents take a while on a busy machine.
describe('documents made at random', { timeout: 60_000 }, () => {
  // The same ones each time.
  let seed = 435
  const random = (max: number) => {
    seed = (seed * 1103515245 + 12345) % 2147483648
    return Math.floor((seed / 2147483648) * max)
  }
  const pick = <T>(list: readonly T[]) => list[random(list.length)]
  const { nodes, marks } = schema
  const WORDS = ['word', ' ', 'a b', '*', '_', '`', '[x]', '# ', '- ', '1. ', '|', '<b>', '&amp;', '!', '\\', '~', 'é', '.', ')', '> ', '+', '=', '---', ':', '"', 'ő_ű', '](', 'https://e.example/x', 'www.e.example']
  const MARKS = [marks.strong.create(), marks.em.create(), marks.strike.create(), marks.code.create(), marks.link.create({ href: 'x y' })]
  const address = schema.text('https://e.example/a_b', [marks.link.create({ href: 'https://e.example/a_b', bare: true })])
  const inline = () => {
    const out = Array.from({ length: random(6) }, () => {
      const chosen = MARKS.filter(() => random(5) === 0)
      if (random(12) === 0) return nodes.hard_break.create()
      if (random(12) === 0) return nodes.image.create({ src: 'api/files/1', alt: pick(WORDS) })
      if (random(12) === 0) return address.mark(chosen.filter((mark) => ![marks.link, marks.code].includes(mark.type)).reduce((set, mark) => mark.addToSet(set), address.marks))
      return schema.text(pick(WORDS) + (random(2) ? pick(WORDS) : ''), chosen.reduce((set, mark) => mark.addToSet(set), Mark.none))
    })
    return out
  }
  const block = (depth: number): Node => {
    const kind = random(depth > 2 ? 4 : 9)
    if (kind === 1) return nodes.heading.create({ level: 1 + random(6) }, inline().filter((node) => node.isText))
    if (kind === 2) return nodes.code_block.create({ lang: pick(['', 'js']) }, schema.text(pick(['x', '```\n\n y', '    z', '~~~'])))
    if (kind === 3) return nodes.horizontal_rule.create()
    if (kind === 4) return nodes.blockquote.create(null, blocks(depth + 1))
    if (kind === 5 || kind === 6) {
      const items = Array.from({ length: 1 + random(3) }, () => nodes.list_item.create(null, blocks(depth + 1)))
      return kind === 5 ? nodes.bullet_list.create(null, items) : nodes.ordered_list.create({ start: random(12) }, items)
    }
    if (kind === 7) {
      const columns = 1 + random(3)
      const row = (type: typeof nodes.table_cell) =>
        nodes.table_row.create(null, Array.from({ length: columns }, () => type.create(null, nodes.paragraph.create(null, inline()))))
      return nodes.table.create(null, [row(nodes.table_header), ...Array.from({ length: random(3) }, () => row(nodes.table_cell))])
    }
    return nodes.paragraph.create(null, inline())
  }
  const blocks = (depth: number): Node[] => Array.from({ length: 1 + random(3) }, () => block(depth))
  /** What a person sees of it: the text, each stretch with its marks, and how the blocks nest. */
  const seen = (node: Node): string => {
    if (node.isTextblock) {
      let line = ''
      node.forEach((child) => {
        const set = child.marks.filter((mark) => mark.type !== marks.wrap).map((mark) => mark.type.name.slice(0, 2)).join()
        for (const char of child.isText ? child.text! : child.type.spec.leafText?.(child) ?? child.type.name) line += /\s/.test(char) && !set.includes('co') ? ' ' : `${char}${set && `<${set}>`}`
      })
      return line.replace(/ +/g, ' ').replace(/^( |hard_break)+|( |hard_break)+$/g, '').replace(/ ?hard_break ?/g, 'hard_break')
    }
    const inside: string[] = []
    node.forEach((child) => {
      const text = seen(child)
      if (text || child.type !== nodes.paragraph) inside.push(`${child.type.name}(${text})`)
    })
    return inside.join()
  }
  /** What reopening `doc`'s Markdown would show differently. */
  const difference = (doc: Node, markdown: string) => {
    // An address reads as a link, whether it was one or not.
    const shown = (node: Node) => seen(node).replace(/,?li(?=[,>])/g, '').replace(/<,?>/g, '').replace(/<,/g, '<')
    const [was, is] = [shown(doc), shown(new Source(markdown).doc)]
    if (was === is) return []
    const at = [...was].findIndex((char, index) => char !== is[index])
    const near = (text: string) => text.slice(Math.max(0, at - 60), at + 60)
    return [`${markdown}\n   was ${near(was)}\n   is  ${near(is)}`]
  }

  it('open the same after being written', () => {
    const wrong: string[] = []
    for (let i = 0; i < 1500; i++) {
      const doc = nodes.doc.create(null, blocks(0))
      wrong.push(...difference(doc, new Source('').write(doc)))
    }
    expect(wrong.slice(0, 3).join('\n=====\n'), `${wrong.length} differ`).toBe('')
  })

  it('open the same after blocks were moved, removed and added in a page', () => {
    const wrong: string[] = []
    for (let i = 0; i < 1500; i++) {
      const source = new Source(Array.from({ length: 1 + random(5) }, () => pick(Object.values(SAMPLES))).join(pick(['\n\n', '\n\n\n'])))
      const page: Node[] = []
      source.doc.forEach((node) => page.push(node))
      for (let change = random(4); change >= 0; change--) {
        const at = random(page.length)
        if (random(3) === 0) page.splice(at, 0, block(1))
        else {
          const [taken] = page.splice(at, 1 + random(2))
          if (random(2) && taken) page.splice(random(page.length + 1), 0, taken)
        }
      }
      const doc = nodes.doc.create(null, page.length ? page : [nodes.paragraph.create()])
      wrong.push(...difference(doc, source.write(doc)))
    }
    expect(wrong.slice(0, 3).join('\n=====\n'), `${wrong.length} differ`).toBe('')
  })
})
