import { describe, expect, it } from 'vitest'
import { Nonsense } from './contract'
import { ask, readDiscussions, type At } from './discussions'

const comment = { id: '7', author: 'Ben', mine: false, body: 'Why?', created_at: '2026-05-04T09:30:00Z' }
const lines = { start: { side: 'old', line: 3 }, end: { side: 'new', line: 4 } }
const place = { version: '1', old_path: 'a', new_path: 'b', lines }
const discussion = { id: '1', place, outdated: false, resolvable: true, resolved: false, comments: [comment] }
const answer = { me: 'Anna', may: { comment: true, resolve: false }, base: 'https://git.example.com/a/b', discussions: [discussion] }

describe('readDiscussions', () => {
  it('reads what the contract says, with defaults for the rest', () => {
    expect(readDiscussions(answer)).toEqual({ ...answer, why_not: null })
    const { place: _, ...whole } = discussion
    expect(readDiscussions({ ...answer, discussions: [whole] }).discussions[0].place).toBeNull()
    expect(readDiscussions({ ...answer, base: 'javascript:alert(1)' }).base).toBe('')
  })

  it('always says why the user can only read', () => {
    const may = { comment: false, resolve: false }
    expect(readDiscussions({ ...answer, may, why_not: 'It’s locked.' }).why_not).toBe('It’s locked.')
    for (const why_not of [undefined, null, '']) expect(readDiscussions({ ...answer, may, why_not }).why_not).toBe('You can only read the comments here.')
  })

  it('refuses anything else', () => {
    const wrong = (more: object) => ({ ...answer, discussions: [{ ...discussion, ...more }] })
    const end = (line: unknown) => ({ place: { ...place, lines: { ...lines, end: { side: 'new', line } } } })
    for (const data of [null, [], {}, { ...answer, may: null }, wrong({ comments: [] }), wrong({ id: 1 }), wrong(end(0)), wrong(end('4'))]) {
      expect(() => readDiscussions(data)).toThrow(Nonsense)
    }
  })
})

describe('ask', () => {
  const at = (respond: () => Response | Promise<Response>): At => ({
    system: { providers: async () => [], ask: async () => respond() },
    provider: { pkg: 'git', name: 'Git', addresses: [], projects: true, reviews: true, graph: false, discussions: true, commits: true, merging: false },
    address: 'https://git.example.com/a/b/-/merge_requests/1',
  })
  const change = { method: 'POST', body: {} } as const
  const failed = async (respond: () => Response | Promise<Response>, changes = true) => {
    const outcome = await ask(at(respond), 'discussions', String, changes ? change : undefined)
    return outcome.ok ? 'ok' : outcome
  }

  it('knows whether a change may have been made', async () => {
    const error = (more: object, status: number) => () => Response.json({ error: 'No.', ...more }, { status })
    expect(await failed(error({}, 403))).toMatchObject({ said: 'No.', unsure: false })
    expect(await failed(error({ unsure: true }, 504))).toMatchObject({ said: 'No.', unsure: true })
    expect(await failed(error({ connect: '/connect?server=1' }, 403))).toMatchObject({ connect: '/pkg/git/connect?server=1' })
    const lost = () => Promise.reject(new TypeError('Failed to fetch'))
    expect(await failed(lost)).toMatchObject({ said: 'git doesn’t answer.', unsure: true })
    expect(await failed(() => new Response('stopped', { status: 502 }))).toMatchObject({ unsure: true })
    expect(await failed(() => new Response('<html>'))).toMatchObject({ unsure: true })
    expect(await failed(lost, false)).toMatchObject({ unsure: false })
  })

  it('takes an answer without a body', async () => {
    expect(await failed(() => new Response(null, { status: 204 }))).toBe('ok')
  })
})
