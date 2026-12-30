import { describe, expect, it } from 'vitest'
import { PROJECTS, readHash, urlOf, writeHash, type Place } from './pageHash'

const project = 'https://git.example.com/example/shop'
const address = `${project}/-/merge_requests/41`

describe('a page’s address', () => {
  it('leads back to where it was written', () => {
    const places: Place[] = [
      PROJECTS,
      { kind: 'project', project, filter: { state: 'open', search: '' } },
      { kind: 'project', project, filter: { state: 'merged', search: 'a+b & “c”=d#e 100%' } },
      { kind: 'graph', project, branch: null },
      { kind: 'graph', project, branch: 'fix/a+b & “c”=d#e' },
      { kind: 'commit', project, commit: 'abc', file: null },
      { kind: 'commit', project, commit: 'abc', file: 'src/a & b/ü?.ts' },
      { kind: 'review', address, commit: null, project },
      { kind: 'review', address: `${address}?x=1&commit=2#note`, commit: 'abc', project },
      { kind: 'review', address, commit: null, project: null },
      { kind: 'review', address: `${address}?x=1&project=2#note`, commit: 'abc', project: null },
    ]
    for (const place of places) expect(readHash(`#${writeHash(place)}`)).toEqual(place)
  })

  it('can be one from before there were pages of projects, or typed by hand', () => {
    const review = (address: string) => ({ kind: 'review', address, commit: null, project: null })
    expect(readHash(`#${encodeURIComponent(address)}`)).toEqual(review(address))
    expect(readHash('#https://git.example.com/a?b=c')).toEqual(review('https://git.example.com/a?b=c'))
    expect(readHash('#100%')).toEqual(review('100%'))
    expect(readHash(`#project=${project}`)).toEqual({ kind: 'project', project, filter: { state: 'open', search: '' } })
  })

  it('has something to show also when it’s wrong', () => {
    expect(readHash('#project=')).toEqual(PROJECTS)
    expect(readHash('#project=%&state=lost&page=3')).toEqual({ kind: 'project', project: '%', filter: { state: 'open', search: '' } })
    expect(readHash('#project=a&view=lost&branch=b')).toMatchObject({ kind: 'project' })
    expect(readHash('#project=a&view=graph&branch=')).toEqual({ kind: 'graph', project: 'a', branch: null })
    expect(readHash(`#project=&review=${address}`)).toMatchObject({ kind: 'review', project: null })
  })

  it('opens in brxsys', () => {
    const place: Place = { kind: 'project', project: 'https://git.example.com/a/b', filter: { state: 'closed', search: '' } }
    const hash = '#project=https%3A%2F%2Fgit.example.com%2Fa%2Fb&state=closed'
    expect(urlOf(place, { pathname: '/pkg/repos/' })).toBe(`/pages/repos/${hash}`)
    expect(urlOf(place, { pathname: '/' })).toBe(`/${hash}`)
  })
})
