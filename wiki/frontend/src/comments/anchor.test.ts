import type { Node } from 'prosemirror-model'
import { describe, expect, it } from 'vitest'
import { Source } from '../editor/markdown'
import { schema } from '../editor/schema'
import { isExact, locate, PageText, readable, type Anchor } from './anchor'

const doc = (markdown: string): Node => new Source(markdown).doc
const text = (markdown: string) => new PageText(doc(markdown))

/** The anchor of the text between `‹` and `›` in a page. */
function anchorIn(marked: string): Anchor {
  const page = text(marked.replace(/[‹›]/g, ''))
  const plain = text(marked).text
  const from = plain.indexOf('‹')
  return page.anchorOf({ from, to: plain.indexOf('›') - 1 })
}

/** The page with what's found of it between `‹` and `›`, or null. */
function find(page: string, ...anchors: Anchor[]): string | null {
  const { text: now } = text(page)
  const found = locate(now, anchors)
  return found && `${now.slice(0, found.from)}‹${now.slice(found.from, found.to)}›${now.slice(found.to)}`
}

const LABELS = 'The dev client ‹reads the labels only when it starts›, so a new label doesn’t show up by itself.'

describe('the text of a page', () => {
  it('is as it reads, with a line for each block', () => {
    expect(text('# A *b*\n\n- one\n- [two](x) `c`\n\n| h |\n|---|\n| d |').text).toBe('A b\none\ntwo c\nh\nd')
    const [one, two] = doc('one\n\ntwo').children
    expect(new PageText(schema.nodes.doc.create(null, [one, schema.nodes.paragraph.create(), two])).text).toBe('one\ntwo')
    expect(text('a ![x](api/files/1) b\\\nc').text).toBe('a \uFFFC b\nc')
  })

  it('maps to the document and back', () => {
    const page = doc('# Head\n\n- one **bold** x\n- two\n\nlast 😀 end')
    const read = new PageText(page)
    for (const piece of ['Head', 'one bold', 'bold', 'x\ntwo', 'two\nlast', '😀', 'end']) {
      const from = read.text.indexOf(piece)
      const range = { from, to: from + piece.length }
      const at = read.inDocument(range)
      expect(page.textBetween(at.from, at.to, '\n')).toBe(piece)
      expect(read.within(at)).toEqual(range)
    }
  })

  it('leaves out the spaces at the ends, and is nothing without text', () => {
    const page = doc('one two three\n\n![x](api/files/1)')
    const read = new PageText(page)
    const range = read.within({ from: 4, to: 9 })!
    expect(read.text.slice(range.from, range.to)).toBe('two')
    expect(read.within({ from: 4, to: 5 })).toBeNull()
    expect(read.within({ from: 3, to: 3 })).toBeNull()
    expect(read.within({ from: 15, to: page.content.size })).toBeNull()
    expect(new PageText(doc('')).within({ from: 0, to: 2 })).toBeNull()
  })

  it('never cuts a character in half', () => {
    const read = text(`${'😀'.repeat(50)}x middle y${'😀'.repeat(50)}`)
    const from = read.text.indexOf('middle')
    for (const shift of [0, 1]) {
      const anchor = read.anchorOf({ from: from - shift, to: from + 6 + shift })
      // It throws on half of one.
      expect(encodeURIComponent(anchor.prefix + anchor.quote) + encodeURIComponent(anchor.suffix)).toBeTruthy()
    }
  })

  it('is shown on one line', () => {
    expect(readable('one\ntwo \uFFFC three')).toBe('one two three')
  })
})

describe('finding a text again', () => {
  const labels = anchorIn(LABELS)

  it('in the same page', () => {
    expect(find(LABELS.replace(/[‹›]/g, ''), labels)).toBe(LABELS)
  })

  it('after an edit before, after, and right next to it', () => {
    const page = LABELS.replace(/[‹›]/g, '')
    expect(find(`# New\n\nMore text.\n\n${page}`, labels)).toBe(`New\nMore text.\n${LABELS}`)
    expect(find(`${page}\n\nMore.`, labels)).toBe(`${LABELS}\nMore.`)
    expect(find(page.replace('The dev client', 'A tunnel'), labels)).toBe(LABELS.replace('The dev client', 'A tunnel'))
    expect(find(page.replace(', so a new label doesn’t show up by itself', ''), labels)).toBe(LABELS.replace(', so a new label doesn’t show up by itself', ''))
  })

  it('after an edit inside it', () => {
    const edited = (from: string, to: string) => {
      const marked = LABELS.replace(from, to)
      expect(find(marked.replace(/[‹›]/g, ''), labels)).toBe(marked)
    }
    edited('labels only', 'manifest’s labels only')
    edited('only when', 'when')
    edited('reads', 'loads')
    edited('starts›', 'is started›')
    edited('reads the labels only when it starts', 'reads every label just when it starts')
  })

  it('after edits inside and around it at once', () => {
    expect(find('A new line.\n\nThe client reads all the labels only when it starts, and a label doesn’t show up.', labels)).toBe(
      'A new line.\nThe client ‹reads all the labels only when it starts›, and a label doesn’t show up.',
    )
  })

  it('with other formatting, and wrapped in the source', () => {
    const page = '- The dev client **reads the** `labels` only\n  when it [starts](x), so a new label doesn’t show up by itself.'
    expect(find(page, labels)).toBe(LABELS)
  })

  it('over several blocks', () => {
    const marked = 'Intro.\n\n- one ‹item\n- another item\n- third› one\n\nEnd.'
    const anchor = anchorIn(marked)
    expect(anchor.quote).toBe('item\nanother item\nthird')
    expect(find('Intro.\n\n- one item\n- a new one\n- another item\n- third one\n\nEnd.', anchor)).toBe('Intro.\none ‹item\na new one\nanother item\nthird› one\nEnd.')
  })

  it('where it was moved to', () => {
    const page = 'First paragraph here.\n\nThe dev client.\n\nSome other text in between, long enough.\n\nNow it reads the labels only when it starts!'
    expect(find(page, labels)).toContain('Now it ‹reads the labels only when it starts›!')
  })

  it('all of it, next to what was around it before', () => {
    const tail = anchorIn('Some words and after.\n\n‹Tail text that ends it.›\n\nLast.')
    expect(find('Some words and after.\n\nLast. Tail text that ends it.', tail)).toBe('Some words and after.\nLast. ‹Tail text that ends it.›')
  })

  it('from its start, with several words added close to that', () => {
    const page = anchorIn('‹Head\n\nSome words here and after.\n\nLast.›')
    expect(find('Head\n\nSome work and more words here and after.\n\nLast.', page)).toBe('‹Head\nSome work and more words here and after.\nLast.›')
  })

  it('not when it was deleted', () => {
    expect(find('The dev client, so a new label doesn’t show up by itself.', labels)).toBeNull()
    expect(find('', labels)).toBeNull()
    expect(find('Something else entirely.', labels)).toBeNull()
    const short = anchorIn('Set the ‹port› in the file, then restart the server.')
    expect(find('Set the in the file, then restart the server. The port is open.', short)).toBeNull()
    expect(find('Set the name in the file, then restart the server.', short)).toBeNull()
  })

  it('not on a line beside it that has the same text, once its own is deleted', () => {
    const list = anchorIn('- one: on\n- two: on\n- three: ‹on›\n- four: on')
    expect(find('- zero: on\n- one: on\n- two: on\n- four: on', list)).toBeNull()
    expect(find('- one: on\n- two: on\n- third: on\n- four: on', list)).toBe('one: on\ntwo: on\nthird: ‹on›\nfour: on')
    const long = anchorIn('- a: restart it after each change\n- b: ‹restart it after each change›')
    expect(find('- a: restart it after each change', long)).toBeNull()
  })

  it('a word that was changed a little', () => {
    const word = anchorIn('Then ‹restart› the server, and wait for it.')
    expect(find('Then restarting the server, and wait for it.', word)).toBe('Then ‹restarting› the server, and wait for it.')
  })

  it('the right one of several that are alike', () => {
    const word = anchorIn('Open the port. Close the ‹port›. Check the port.')
    expect(find('Open the port. Close the port. Check the port.', word)).toBe('Open the port. Close the ‹port›. Check the port.')
    expect(find('Open the port first. Close the port. Check the port.', word)).toBe('Open the port first. Close the ‹port›. Check the port.')

    const lines = Array.from({ length: 40 }, () => 'the same line').join('\n\n')
    const { text: all } = text(lines)
    const from = 14 * 20
    const anchor = text(lines).anchorOf({ from, to: from + 13 })
    expect(locate(all, [anchor])).toEqual({ from, to: from + 13 })
    // As it was last goes before as it was at first, which fits elsewhere now.
    const last = { ...anchor, suffix: anchor.suffix.replace(/.$/, 'x') }
    expect(locate(all, [last, { ...anchor, position: 0 }])).toEqual({ from, to: from + 13 })
  })

  it('what it was at first, once the page goes back', () => {
    const now = anchorIn('The dev client ‹r›, so a new label doesn’t show up by itself.')
    expect(find(LABELS.replace(/[‹›]/g, ''), now, labels)).toBe(LABELS)
    const rewritten = anchorIn('A tunnel ‹takes them at the start›.')
    expect(find(LABELS.replace(/[‹›]/g, ''), rewritten, labels)).toBe(LABELS)
  })

  it('a long text, edited in the middle', () => {
    const words = Array.from({ length: 600 }, (_, index) => `word${index}`)
    const page = (list: string[]) => `Before it. ${list.join(' ')} After it.`
    const quote = text(page(words)).anchorOf({ from: 11, to: page(words).length - 10 })
    const changed = [...words.slice(0, 250), 'new', ...words.slice(300)]
    expect(find(page(changed), quote)).toBe(`Before it. ‹${changed.join(' ')}› After it.`)
  })

  it('text without spaces between words', () => {
    const anchor = anchorIn('首先安装软件包。‹然后重新启动服务器›，等待完成。')
    expect(find('首先安装软件包。然后再重新启动服务器，等待完成。', anchor)).toBe('首先安装软件包。‹然后再重新启动服务器›，等待完成。')
  })

  it('in a long page without a noticeable wait', () => {
    const page = Array.from({ length: 60_000 }, (_, index) => `w${index % 5000}`).join(' ')
    const now = performance.now()
    expect(locate(page, [labels])).toBeNull()
    expect(performance.now() - now).toBeLessThan(1500)
  })

  it('tells whether anything around it changed', () => {
    expect(isExact(text(LABELS.replace(/[‹›]/g, '')).text, labels)).toBe(true)
    expect(isExact(text(LABELS.replace(/[‹›]/g, '').replace('dev', 'new')).text, labels)).toBe(false)
  })
})
