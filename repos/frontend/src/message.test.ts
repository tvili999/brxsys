import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { Markdown } from './Markdown'
import { asMarkdown, splitMessage } from './message'

const html = (body: string) => renderToStaticMarkup(createElement(Markdown, { text: asMarkdown(body), base: '' }))

describe('splitMessage', () => {
  it('takes the first line with a text as the title', () => {
    expect(splitMessage('Title\n\nBody\n\nMore\n')).toEqual({ title: 'Title', body: 'Body\n\nMore' })
    expect(splitMessage('\n\nTitle\r\n\r\nBody\r\nmore')).toEqual({ title: 'Title', body: 'Body\nmore' })
    expect(splitMessage('Title\nBody')).toEqual({ title: 'Title', body: 'Body' })
    expect(splitMessage('Title')).toEqual({ title: 'Title', body: '' })
  })

  it('has no title without a message', () => {
    for (const none of ['', '\n', ' \n\t\n']) expect(splitMessage(none)).toEqual({ title: null, body: '' })
  })

  it('keeps the indentation that Markdown needs', () => {
    expect(splitMessage('Title\n\n    code\n').body).toBe('    code')
  })
})

describe('a message as Markdown', () => {
  it('lets lines that were wrapped by hand flow together', () => {
    expect(html('These lines were\nwrapped by hand.')).not.toContain('<br')
    expect(html('- A point that was\n  wrapped by hand')).not.toContain('<br')
    expect(html('Note: this was\nwrapped by hand.')).not.toContain('<br')
  })

  it('keeps each trailer on a line of its own', () => {
    const trailers = 'Co-authored-by: Ben <ben@example.com>\nReviewed-by: Anna\nFixes: #12'
    expect(html(`Some text.\n\n${trailers}`).match(/<br/g)).toHaveLength(2)
    expect(html(trailers).match(/<br/g)).toHaveLength(2)
    expect(html('Some text\nthat goes on.\nCo-authored-by: Ben\nSigned-off-by: Anna').match(/<br/g)).toHaveLength(2)
    expect(html('Change-Id: I12\n(cherry picked from commit 12ab)').match(/<br/g)).toHaveLength(1)
    expect(html('Reviewed-by: Anna, who\n  read all of it\nFixes: #12').match(/<br/g)).toHaveLength(1)
    expect(html(`Some text\nthat goes on.\n\n${trailers}\n \nFixes: #13`).match(/<br/g)).toHaveLength(2)
  })

  it('formats lists, bold text and code', () => {
    const shown = html('**Scope:**\n\n - A `list`\n - of two')
    expect(shown).toContain('<strong>Scope:</strong>')
    expect(shown.match(/<li>/g)).toHaveLength(2)
    expect(shown).toContain('<code>list</code>')
  })

  it('shows HTML as text, and loads no images', () => {
    const shown = html('<h1>No</h1>\n<img src="x" onerror="alert(1)">\n\n![A picture](https://example.com/a.png) [bad](javascript:alert(1))')
    expect(shown).not.toMatch(/<h1|<img|javascript:/)
    expect(shown).toContain('&lt;img src=')
    expect(shown).toContain('href="https://example.com/a.png"')
  })
})
