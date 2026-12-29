import { describe, expect, it } from 'vitest'
import { Source } from '../editor/markdown'
import { schema } from '../editor/schema'
import { common, compare, compareTitles, type Change } from './changes'

/** The compared page as text: `[-removed-]` and `{+added+}`, whole blocks and items with their type. */
function shown(old: string, next: string): string {
  const { doc, ranges } = compare(old, next)
  doc.check()
  const marks: { pos: number; text: string; order: number }[] = []
  for (const { from, to, change, whole } of ranges) {
    const [open, close] = change === 'removed' ? ['[-', '-]'] : ['{+', '+}']
    const name = whole ? `${doc.nodeAt(from)!.type.name}:` : ''
    marks.push({ pos: from, text: open + name, order: 1 }, { pos: to, text: close, order: 0 })
  }
  marks.sort((a, b) => a.pos - b.pos || a.order - b.order)
  let out = ''
  let pos = 0
  const upTo = (to: number) => {
    out += doc.textBetween(pos, to, '|', (leaf) => `<${leaf.type.name}>`)
    pos = to
  }
  for (const mark of marks) {
    upTo(mark.pos)
    out += mark.text
  }
  upTo(doc.content.size)
  return out
}

/** One side of a comparison: the document without what the other side has. */
function side(old: string, next: string, drop: Change): string {
  const { doc, ranges } = compare(old, next)
  const dropped = (pos: number) => ranges.some((range) => range.change === drop && range.from <= pos && pos < range.to)
  let text = ''
  doc.descendants((node, pos) => {
    if (node.isText) text += [...node.text!].filter((_, at) => !dropped(pos + at)).join('')
    else if (node.isLeaf && !dropped(pos)) text += `<${node.type.name}>`
  })
  return text
}

const plain = (markdown: string) => {
  let text = ''
  new Source(markdown).doc.descendants((node) => {
    if (node.isLeaf) text += node.isText ? node.text : `<${node.type.name}>`
  })
  return text
}

describe('the longest common run', () => {
  const run = (a: string, b: string) =>
    common([...a], [...b])
      .map(([i, j]) => {
        expect(a[i]).toBe(b[j])
        return a[i]
      })
      .join('')

  it('is found', () => {
    expect(run('', 'abc')).toBe('')
    expect(run('abc', 'abc')).toBe('abc')
    expect(run('abcabba', 'cbabac')).toHaveLength(4)
    expect(run('xaxbxc', 'abc')).toBe('abc')
    expect(run('abc', 'xyz')).toBe('')
  })

  it('goes on within a time when everything changed', () => {
    const list = (name: string) => Array.from({ length: 20_000 }, (_, i) => `${name}${i}`)
    expect(common(['first', ...list('a')], ['first', ...list('b')])).toEqual([[0, 0]])
  })
})

describe('text', () => {
  it('is compared by word', () => {
    expect(shown('After changing one, restart the container.', 'After changing one, recreate the container.')).toBe(
      'After changing one, [-restart-]{+recreate+} the container.',
    )
    expect(shown('one two three', 'one three')).toBe('one [-two -]three')
    expect(shown('Hello, world', 'Hello, big world')).toBe('Hello, {+big +}world')
    expect(shown('a b c d keep this text', 'w x y z keep this text')).toBe('[-a b c d-]{+w x y z+} keep this text')
  })

  it('shows a change of format, a link and an image', () => {
    expect(shown('some bold text', 'some **bold** text')).toBe('some [-bold-]{+bold+} text')
    expect(shown('go [there](#/page/1) now', 'go [there](#/page/2) now')).toBe('go [-there-]{+there+} now')
    expect(shown('see it: ![a](api/files/1)', 'see it: ![a](api/files/2)')).toBe('see it: [-<image>-]{+<image>+}')
  })

  it('that has little in common is replaced as a whole', () => {
    expect(shown('Something about ports.', 'Nothing else matters here')).toBe('[-paragraph:Something about ports.-]{+paragraph:Nothing else matters here+}')
  })

  it('in code keeps its lines', () => {
    expect(shown('```sh\nrun a\nrun b\n```', '```sh\nrun a\nrun c\n```')).toBe('run a\nrun [-b-]{+c+}')
  })
})

describe('blocks', () => {
  it('are added and removed where they were', () => {
    expect(shown('# A\n\none\n\ntwo', '# A\n\nnew one here\n\ntwo\n\n---')).toBe('A|{+new +}one{+ here+}|two{+horizontal_rule:<horizontal_rule>+}')
    expect(shown('one\n\ntwo', 'one')).toBe('one[-paragraph:two-]')
    expect(shown('', 'one\n\n- two')).toBe('{+paragraph:one+}{+bullet_list:two+}')
    expect(shown('one', '')).toBe('[-paragraph:one-]')
    expect(shown('', '')).toBe('')
  })

  it('of another kind are replaced', () => {
    expect(shown('## Title', '### Title')).toBe('[-heading:Title-]{+heading:Title+}')
    expect(shown('Title', '## Title')).toBe('[-paragraph:Title-]{+heading:Title+}')
    // Not one diagram out of the two.
    expect(shown('```mermaid\ngraph TD; a-->b\n```', '```mermaid\ngraph TD; a-->c\n```')).toBe(
      '[-code_block:graph TD; a-->b-]{+code_block:graph TD; a-->c+}',
    )
  })

  it('only written another way are the same', () => {
    for (const [old, next] of [
      ['* a\n* b', '- a\n- b'],
      ['*a* __b__', '_a_ **b**'],
      ['one\ntwo', 'one two'],
      ['Title\n=====', '# Title\n\n'],
    ]) {
      expect(compare(old, next).ranges, next).toEqual([])
    }
  })
})

describe('lists and tables', () => {
  it('are compared by item, at every level', () => {
    expect(shown('- one\n- two\n  - deep thing', '- one\n- new\n- two\n  - deep other thing')).toBe('one{+list_item:new+}two|deep {+other +}thing')
  })

  it('show a task that was checked, and not all that is under it', () => {
    expect(shown('- [ ] buy milk\n  - fresh', '- [x] buy milk\n  - fresh')).toBe('[-list_item:buy milk-]{+paragraph:buy milk+}fresh')
  })

  it('show rows, cells and columns', () => {
    const table = '| Name | Port |\n|---|---|\n| web | 80 |\n| api | 81 |'
    expect(shown(table, table.replace('80', '8080'))).toBe('Name|Port|web|[-80-]{+8080+}|api|81')
    expect(shown(table, `${table}\n| db | 5432 |`)).toBe('Name|Port|web|80|api|81{+table_row:db|5432+}')
    expect(shown(table, '| Name | Host | Port |\n|---|---|---|\n| web | a | 80 |\n| api | b | 81 |')).toBe(
      'Name{+table_header:Host+}Port|web{+table_cell:a+}80|api{+table_cell:b+}81',
    )
    expect(shown(table, '| Name |\n|---|\n| web |')).toBe('Name[-table_header:Port-]web[-table_cell:80-][-table_cell:api-][-table_cell:81-]')
  })
})

it('compares a long page whose every paragraph changed', () => {
  const page = (word: string, count: number) => Array.from({ length: count }, (_, i) => `Paragraph ${i} has some ${word} text in it, and goes on for a while.`).join('\n\n')
  for (const count of [450, 2000]) {
    const { ranges } = compare(page('old', count), page('new', count))
    expect(ranges).toHaveLength(2 * count)
    expect(ranges.some((range) => range.whole)).toBe(false)
  }
})

it('titles are compared by word', () => {
  expect(compareTitles('Dev tunnels', 'Dev tunnel notes')).toEqual([
    { text: 'Dev ', change: null },
    { text: 'tunnels', change: 'removed' },
    { text: 'tunnel notes', change: 'added' },
  ])
  expect(compareTitles('Same', 'Same')).toEqual([{ text: 'Same', change: null }])
})

/** Whatever changed, taking the marked parts away gives back the page before and after. */
it('has both pages in it, whatever the change', { timeout: 60_000 }, () => {
  const pieces = [
    '# Title',
    'Some text that is *long* enough\nto wrap `code` and [a link](#/page/3).',
    'Some text that was **long** enough to be kept, with ![x](api/files/1)',
    '- one\n- two\n  1. deep\n  2. deeper',
    '- one\n- [ ] two\n- three',
    '- [x] two\n- three\n\n  more of three',
    '> quoted\n>\n> - list',
    '| a | b |\n|---|---|\n| 1 | 2 |',
    '| a | c | b |\n|---|---|---|\n| 1 | 3 | 2 |\n| 4 | 5 | 6 |',
    '| b |\n|---|\n| x<br>y |',
    '```js\nlet a = 1\n```',
    '```js\nlet a = 2\nlet b\n```',
    '<div>raw</div>',
    '---',
    'Note[^1]\n\n[^1]: the note',
  ]
  let seed = 7
  const random = (below: number) => (seed = (seed * 48271) % 2147483647) % below
  const page = () => Array.from({ length: random(7) }, () => pieces[random(pieces.length)]).join('\n\n')
  for (let round = 0; round < 400; round++) {
    const [old, next] = [page(), page()]
    const { doc } = compare(old, next)
    doc.check()
    expect(doc.type).toBe(schema.nodes.doc)
    expect(side(old, next, 'added'), `${old}\n=>\n${next}`).toBe(plain(old))
    expect(side(old, next, 'removed'), `${old}\n=>\n${next}`).toBe(plain(next))
  }
})
