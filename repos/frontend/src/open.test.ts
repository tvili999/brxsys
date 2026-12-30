import { describe, expect, it } from 'vitest'
import { chooseProvider, openReview, type Known, type System } from './open'

const address = 'https://git.example.com/group/project/-/merge_requests/41'
const review = {
  title: 'A title',
  number: '!41',
  state: 'open',
  author: 'Anna',
  source_branch: 'a',
  target_branch: 'main',
  url: address,
  version: '1',
}
const file = { old_path: 'a', new_path: 'a', change: 'changed', added: 1, removed: 0, diff: '@@ -0,0 +1 @@\n+a\n' }
const provider = { name: 'Git', addresses: ['https://git.example.com/'] }

type Answer = { status?: number; body: unknown } | string | 'never'

/** A system whose package `git` gives these answers, by the last part of the path. */
function system(answers: Record<string, Answer>, packages: string[] | null = ['git']) {
  const asked: string[] = []
  const all: Record<string, Answer> = {
    provider: { body: provider },
    review: { body: review },
    files: { body: { version: '1', files: [file] } },
    ...answers,
  }
  const stub: System = {
    providers: async () => packages,
    ask: async (pkg, path) => {
      asked.push(`${pkg}${path}`)
      const answer = all[/v1\/(\w+)/.exec(path)![1]]
      if (answer === 'never') throw new DOMException('timed out', 'TimeoutError')
      if (typeof answer === 'string') return new Response(answer, { status: 502 })
      return Response.json(answer.body, { status: answer.status ?? 200 })
    },
  }
  return { stub, asked }
}

const open = (answers: Record<string, Answer>, value = address) => openReview(system(answers).stub, value)
const problem = async (answers: Record<string, Answer>, value?: string) => {
  const outcome = await open(answers, value)
  return outcome.state === 'failed' ? outcome.problem : outcome.state
}

describe('chooseProvider', () => {
  const known = (pkg: string, ...addresses: string[]): Known => ({ pkg, name: pkg, addresses, projects: true, reviews: true, graph: false, discussions: false, commits: false, merging: false })
  const choose = (value: string, ...providers: Known[]) => chooseProvider(new URL(value), providers)?.pkg ?? null

  it('goes by the host, the scheme and the port', () => {
    const git = known('git', 'https://git.example.com')
    expect(choose(address, git)).toBe('git')
    expect(choose(address.toUpperCase().replace('/GROUP', '/group'), git)).toBe('git')
    for (const other of [
      'http://git.example.com/a',
      'https://git.example.com:8443/a',
      'https://git.example.com.evil.example/a',
      'https://git.example.com@evil.example/a',
      'https://evil.example/https://git.example.com/a',
    ]) {
      expect(choose(other, git)).toBe(null)
    }
  })

  it('goes by whole parts of the path', () => {
    const git = known('git', 'https://example.com/gitlab')
    expect(choose('https://example.com/gitlab/a/b', git)).toBe('git')
    expect(choose('https://example.com/gitlab2/a/b', git)).toBe(null)
    expect(choose('https://example.com/', git)).toBe(null)
  })

  it('takes the one that fits the most, then the first by name', () => {
    const all = [known('z', 'https://example.com/'), known('b', 'https://example.com/x/'), known('a', 'https://example.com/x')]
    expect(choose('https://example.com/x/1', ...all)).toBe('a')
    expect(choose('https://example.com/y/1', ...all)).toBe('z')
  })

  it('passes over addresses that aren’t any', () => {
    expect(choose(address, known('git', '', 'git.example.com', 'javascript:alert(1)'))).toBe(null)
  })
})

describe('openReview', () => {
  it('asks the provider for the merge request and its files', async () => {
    const { stub, asked } = system({})
    const outcome = await openReview(stub, ` ${address}?x=1&y#note `)
    expect(outcome).toMatchObject({ state: 'ready', review, provider: { pkg: 'git' }, files: { incomplete: false } })
    const url = encodeURIComponent(`${address}?x=1&y#note`)
    expect(asked).toEqual(['git/review/v1/provider', `git/review/v1/review?url=${url}`, `git/review/v1/files?url=${url}&version=1`])
  })

  it('has the version the files are from', async () => {
    const outcome = await open({ files: { body: { version: '2', files: [] } } })
    expect(outcome).toMatchObject({ review: { version: '2' } })
  })

  it('says what’s wrong with the address', async () => {
    for (const value of ['41', '', '!41', 'javascript:alert(1)', 'git.example.com/a', `${address}/${'a'.repeat(2000)}`]) {
      expect(await problem({}, value)).toEqual({ kind: 'not-an-address' })
    }
    expect(await problem({}, 'https://other.example/1')).toEqual({ kind: 'no-provider', host: 'other.example', silent: [] })
    expect(await problem({ review: { status: 400, body: { error: 'No.' } } })).toEqual({ kind: 'not-a-review', said: 'No.' })
  })

  it('names the providers that didn’t say what they handle', async () => {
    for (const answer of ['never', 'The package isn’t responding.', { body: [] }] as Answer[]) {
      expect(await problem({ provider: answer })).toMatchObject({ kind: 'no-provider', silent: ['git'] })
    }
  })

  it('tells the failures apart', async () => {
    const failing = (status: number) => problem({ review: { status, body: { error: 'Why.' } } })
    expect(await failing(404)).toEqual({ kind: 'missing', said: 'Why.' })
    expect(await failing(502)).toEqual({ kind: 'unreachable', said: 'Why.' })
    expect(await failing(500)).toEqual({ kind: 'refused', said: 'Why.' })
    expect(await failing(403)).toEqual({ kind: 'refused', said: 'Why.' })
    for (const answer of ['never', 'nonsense', { body: { ...review, state: 'lost' } }] as Answer[]) {
      expect(await problem({ review: answer })).toMatchObject({ kind: 'unreachable' })
    }
    const signedOut = await openReview(system({}, null).stub, address)
    expect(signedOut).toMatchObject({ problem: { kind: 'signed-out' } })
  })

  it('doesn’t take a link that isn’t to a page', async () => {
    expect(await problem({ review: { body: { ...review, url: 'javascript:alert(1)' } } })).toMatchObject({ kind: 'unreachable' })
  })

  it('leads to the provider’s page to connect an account, and nowhere else', async () => {
    const connect = (path: string) => open({ review: { status: 403, body: { error: 'Connect.', connect: path } } })
    expect(await connect('/connect?to=x')).toMatchObject({ state: 'connect', page: '/pkg/git/connect?to=x' })
    for (const path of ['/../agent/', '/%2e%2e/agent/', '/a/../../agent/', '/..\\agent/']) {
      expect(await connect(path)).toMatchObject({ state: 'failed' })
    }
  })
})
