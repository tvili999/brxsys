import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { excerpt, linkIn } from './excerpt'
import { Markdown } from './Markdown'

const base = 'https://git.example.com/group/project'

it('links only to web pages, and relative ones under the project', () => {
  expect(linkIn(base, '/uploads/1/a.png')).toBe(`${base}/uploads/1/a.png`)
  expect(linkIn(`${base}/`, 'docs/a.md')).toBe(`${base}/docs/a.md`)
  expect(linkIn(base, 'https://example.org/x')).toBe('https://example.org/x')
  expect(linkIn(base, '//example.org/x')).toBe('https://example.org/x')
  for (const href of ['javascript:alert(1)', 'data:text/html,x', ' JavaScript:x', '#fn', '', undefined]) expect(linkIn(base, href)).toBeNull()
  expect(linkIn('', '/uploads/a.png')).toBeNull()
})

it('takes the Markdown out of an excerpt', () => {
  expect(excerpt('## Title\n\n- [x] **Give** this `number` a [name](https://example.org "x")\n> why')).toBe('Title Give this number a name why')
  expect(excerpt('```ts\na_b * c\n```')).toBe('a_b * c')
  expect(excerpt('x'.repeat(5000))).toHaveLength(201)
})

describe('Markdown', () => {
  const show = (text: string) => renderToStaticMarkup(createElement(Markdown, { text, base }))

  it('shows no HTML, scripts or forms of a comment', () => {
    const html = show('<script>alert(1)</script>\n\n<form action="/x"><input name="a"></form>\n\n<img src=x onerror=alert(1)> <b>x</b>')
    expect(html).not.toMatch(/<(script|form|input|img|b)\b/)
    expect(html).toContain('&lt;form')
  })

  it('links images instead of loading them, and opens links in a new tab', () => {
    const html = show('![Shot](/uploads/1/a.png) [bad](javascript:alert(1)) ![x](data:image/png;base64,AA)')
    expect(html).toContain(`<a href="${base}/uploads/1/a.png" target="_blank" rel="noopener noreferrer">Shot</a>`)
    expect(html).not.toMatch(/<img|javascript:|data:/)
  })

  it('shows the tasks of a list without fields', () => {
    const html = show('- [ ] One\n- [x] Two')
    expect(html).not.toContain('<input')
    expect(html).toMatch(/aria-label="Not done">☐<\/span> One[^]*aria-label="Done">☑<\/span> Two/)
  })

  it('makes one link of an image in a link', () => {
    const html = show('[![Build](https://example.org/a.svg)](https://example.org/build)')
    expect(html.match(/<a /g)).toHaveLength(1)
    expect(html).toContain('href="https://example.org/build"')
    expect(html).toContain('Build')
  })
})
