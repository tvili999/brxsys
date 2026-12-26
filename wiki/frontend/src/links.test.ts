import { describe, expect, it } from 'vitest'
import { headingOf, linkedFile, linkedPage, linkText, pageOfHash, pageUrl, routeOf, safeHref } from './links'

const shell = { origin: 'https://brxsys.example', pathname: '/pkg/dev_wiki/' }
const alone = { origin: 'http://localhost:5173', pathname: '/' }

describe('links to pages', () => {
  it('are the shell’s, by id', () => {
    expect(pageUrl(12, shell)).toBe('https://brxsys.example/pages/dev_wiki/#/page/12')
    expect(pageUrl(12, alone)).toBe('http://localhost:5173/#/page/12')
  })

  it('are told in every form', () => {
    expect(linkedPage('#/page/12', shell)).toBe(12)
    expect(linkedPage(pageUrl(12, shell), shell)).toBe(12)
    expect(linkedPage('https://brxsys.example/pkg/dev_wiki/#/page/12', shell)).toBe(12)
    expect(linkedPage(pageUrl(12, alone), alone)).toBe(12)
  })

  it('can go to a heading', () => {
    const url = pageUrl(12, shell, 'tükör-1')
    expect(url).toBe('https://brxsys.example/pages/dev_wiki/#/page/12?at=t%C3%BCk%C3%B6r-1')
    for (const href of [url, '#/page/12?at=t%C3%BCk%C3%B6r-1']) {
      expect(linkedPage(href, shell)).toBe(12)
      expect(headingOf(href)).toBe('tükör-1')
    }
    expect(routeOf('#/page/12?at=x')).toBe(12)
    for (const href of ['#/page/12', '#/page/12?at=', '#/page/12?at=%', 'https://a.example', '']) expect(headingOf(href), href).toBeNull()
  })

  it('have an id the API takes, however long the number', () => {
    expect(pageOfHash('#/page/99999999999999999999999')).toBe(Number.MAX_SAFE_INTEGER)
  })

  it('aren’t other links', () => {
    for (const href of [
      undefined,
      '',
      '#heading',
      '#/page/',
      '#/page/12x',
      'https://brxsys.example/pages/kanban/#/page/12',
      'https://brxsys.example.org/pages/dev_wiki/#/page/12',
      'https://brxsys.example/pages/dev_wiki/',
      'https://other.example/#/page/12',
    ])
      expect(linkedPage(href, shell), href).toBeNull()
  })
})

it('takes a wrong id in the URL for a page there isn’t, not for no page', () => {
  expect(routeOf('#/page/12')).toBe(12)
  expect(routeOf('#/deleted')).toBe('deleted')
  for (const hash of ['#/page/abc', '#/page/-1', '#/page/1/2', '#/page/12x']) expect(routeOf(hash), hash).toBe(0)
  for (const hash of ['', '#', '#/page/', '#/other']) expect(routeOf(hash), hash).toBeNull()
})

it('tells links to files', () => {
  expect(linkedFile('api/files/3')).toBe(3)
  expect(linkedFile('./api/files/3')).toBe(3)
  for (const href of ['/api/files/3', 'api/files/3/x', 'https://other.example/api/files/3', undefined]) expect(linkedFile(href)).toBeNull()
})

it('escapes names in link texts', () => {
  expect(linkText('a [b] \\ c.png')).toBe('a \\[b\\] \\\\ c.png')
})

it('opens only addresses that can’t run anything', () => {
  for (const href of ['https://a.example', 'mailto:a@b.example', '#/page/1', 'api/files/1', 'a/b:c']) expect(safeHref(href)).toBe(href)
  for (const href of ['javascript:alert(1)', ' JavaScript:alert(1)', '\u0001javascript:x', 'java\tscript:x', 'java\r\nscript:x', 'data:text/html,x', 'vbscript:x']) expect(safeHref(href), href).toBeNull()
})
