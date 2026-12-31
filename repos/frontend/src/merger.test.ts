import { describe, expect, it } from 'vitest'
import type { At } from './discussions'
import { Merger } from './merger'
import type { Merging, Why } from './merging'
import type { Clock } from './talk'

const lost = () => Promise.reject(new TypeError('Failed to fetch'))
const refused = (error: string, more: object = {}) => async () => Response.json({ error, ...more }, { status: 409 })
type Behaviour = (done: () => unknown) => Promise<Response>
const CHOICES = { delete_branch: true, squash: false }

function open() {
  const now: Merging = {
    version: '1',
    state: 'open',
    me: 'Anna',
    may_merge: true,
    blocked: null,
    pipeline: null,
    behind: 0,
    delete_branch: { on: true, fixed: false },
    squash: { on: false, fixed: false },
    merged: null,
    failed: null,
  }
  const world = { now, next: [] as Behaviour[], sent: [] as unknown[], reads: true, waited: [] as number[], meanwhile: () => {} }
  const put = (more: Partial<Merging>) => (world.now = { ...world.now, ...more })
  const because = (why: Why | null) => put({ blocked: why && { why, said: null } })
  const at: At = {
    system: {
      providers: async () => [],
      async ask(_, path, __, change) {
        if (!change) return world.reads ? Response.json(world.now) : refused('Too often.')()
        world.sent.push(change.body)
        const isMerge = path.includes('/merge?')
        const done = () => (isMerge ? put({ state: 'merged', merged: { by: 'Anna', at: '' } }) : because('rebasing'))
        const behaviour = world.next.shift()
        return behaviour ? behaviour(done) : Response.json(done())
      },
    },
    provider: { pkg: 'git', name: 'Git', addresses: [], projects: true, reviews: true, graph: false, discussions: true, commits: true, merging: true },
    address: 'https://git.example.com/1',
  }
  const clock: Clock = {
    now: () => 0,
    async wait(ms) {
      world.waited.push(ms)
      world.meanwhile()
    },
    seen: async () => {},
  }
  const merger = new Merger(at, clock)
  const step = () => merger.snapshot().step
  const shown: string[] = []
  const rebase = () => merger.rebase('1', () => shown.push(merger.snapshot().known!.version))
  return { world, put, because, merger, step, rebase, shown }
}

describe('merging', () => {
  it('sends the version and the choices once', async () => {
    const { world, merger, step } = open()
    await merger.refresh()
    const merging = merger.merge('1', CHOICES)
    expect(step()).toEqual({ kind: 'merging' })
    await Promise.all([merging, merger.merge('1', CHOICES), merger.rebase('1', () => {})])
    expect(world.sent).toEqual([{ version: '1', ...CHOICES }])
    expect([merger.snapshot().known?.merged?.by, step()]).toEqual(['Anna', null])
  })

  it('finds a merge that wasn’t answered', async () => {
    const { world, merger, step } = open()
    world.next = [(done) => (done(), lost())]
    await merger.merge('1', CHOICES)
    expect([merger.snapshot().known?.state, step(), world.waited]).toEqual(['merged', null, []])
  })

  it('finds one that arrives late', async () => {
    const { world, put, merger, step } = open()
    world.next = [lost]
    world.meanwhile = () => world.waited.length === 2 && put({ state: 'merged' })
    await merger.merge('1', CHOICES)
    expect([merger.snapshot().known?.state, step(), world.sent.length]).toEqual(['merged', null, 1])
  })

  it('looks for a while before it can be tried again', async () => {
    const { world, merger, step } = open()
    world.next = [lost]
    await merger.merge('1', CHOICES)
    expect([step(), world.waited]).toEqual([{ kind: 'missing' }, [3000, 8000]])
    await merger.merge('1', CHOICES)
    expect([merger.snapshot().known?.state, world.sent.length]).toEqual(['merged', 2])
  })

  it('doesn’t say that it isn’t merged while it can’t look', async () => {
    const { world, merger, step } = open()
    world.next = [(done) => (done(), (world.reads = false), lost())]
    await merger.merge('1', CHOICES)
    expect(step()).toEqual({ kind: 'unclear', said: 'Too often.', connect: null })
    merger.forget()
    expect(step()?.kind).toBe('unclear')
    world.reads = true
    await merger.lookAgain('1')
    expect([merger.snapshot().known?.state, step(), world.sent.length]).toEqual(['merged', null, 1])
  })

  it('says a refusal, and one for a newer version', async () => {
    const { world, put, merger, step } = open()
    world.next = [refused('An approval is missing.')]
    await merger.merge('1', CHOICES)
    expect(step()).toEqual({ kind: 'refused', said: 'An approval is missing.', connect: null })
    put({ version: '2' })
    world.next = [refused('There’s a newer one.', { outdated: true })]
    await merger.merge('1', CHOICES)
    expect([step(), merger.snapshot().known?.version, world.now.state]).toEqual([{ kind: 'outdated' }, '2', 'open'])
    merger.start()
    expect(step()).toBeNull()
  })

  it('isn’t refused when it’s merged already', async () => {
    const { world, put, merger, step } = open()
    world.next = [() => (put({ state: 'merged' }), refused('No.')())]
    await merger.merge('1', CHOICES)
    expect([merger.snapshot().known?.state, step()]).toEqual(['merged', null])
  })

  it('says after no answer that there’s a newer version', async () => {
    const { world, put, merger, step } = open()
    world.next = [() => (put({ version: '2' }), lost())]
    await merger.merge('1', CHOICES)
    expect(step()).toEqual({ kind: 'outdated' })
  })

  it('isn’t undone by an answer from before it', async () => {
    const { merger } = open()
    const asked = merger.refresh()
    await merger.merge('1', CHOICES)
    await asked
    expect(merger.snapshot().known?.state).toBe('merged')
  })
})

describe('rebasing', () => {
  it('shows the new version once it’s there', async () => {
    const { world, put, because, rebase, shown, step } = open()
    because('behind')
    world.meanwhile = () => world.waited.length === 3 && put({ version: '2', blocked: { why: 'pipeline_running', said: null } })
    const rebasing = rebase()
    expect(step()).toEqual({ kind: 'rebasing' })
    await rebasing
    expect([shown, step(), world.waited.length]).toEqual([['2'], null, 3])
  })

  it('shows one that was done at once', async () => {
    const { world, put, rebase, shown } = open()
    world.next = [async () => Response.json(put({ version: '2' }))]
    await rebase()
    expect([shown, world.waited]).toEqual([['2'], []])
  })

  it('says why it failed', async () => {
    const { world, put, rebase, shown, step } = open()
    world.meanwhile = () => put({ blocked: { why: 'conflicts', said: null }, failed: 'Resolve all conflicts.' })
    await rebase()
    expect([step(), shown]).toEqual([{ kind: 'rebase-failed', said: 'Resolve all conflicts.', connect: null }, []])
    world.next = [refused('You can’t push.')]
    await rebase()
    expect(step()).toMatchObject({ kind: 'rebase-failed', said: 'You can’t push.' })
  })

  it('goes on after no answer, if it began', async () => {
    const { world, put, rebase, shown, step } = open()
    world.next = [(done) => (done(), lost())]
    world.meanwhile = () => put({ version: '2', blocked: null })
    await rebase()
    expect([shown, step()]).toEqual([['2'], null])
  })

  it('says after no answer that it didn’t begin', async () => {
    const { world, rebase, shown, step } = open()
    world.next = [lost]
    await rebase()
    expect([shown, step()?.kind, world.sent.length]).toEqual([[], 'rebase-failed', 1])
  })

  it('ends with the page', async () => {
    const { world, merger, rebase, shown, step } = open()
    world.meanwhile = () => merger.stop()
    await rebase()
    expect([shown, step(), world.waited.length]).toEqual([[], null, 1])
  })
})
