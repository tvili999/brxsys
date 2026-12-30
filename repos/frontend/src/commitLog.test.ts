import { describe, expect, it } from 'vitest'
import { CommitLog } from './commitLog'
import type { At } from './discussions'

const settle = () => new Promise((done) => setTimeout(done, 5))

function provider(ids: string[]) {
  const world = {
    ids,
    asked: [] as string[],
    waiting: [] as (() => void)[],
    holdsCounts: false,
    failing: false,
  }
  const listed = (id: string) => ({ id, author: 'Anna', created_at: '', message: id })
  const at: At = {
    system: {
      providers: async () => [],
      async ask(_, path) {
        const [name, version] = [path.split(/v1\/|\?/)[1], /version=(\w+)/.exec(path)?.[1]]
        world.asked.push(name)
        const { ids: now } = world
        if (world.failing) return Response.json({ error: 'Down.' }, { status: 502 })
        if (name === 'commits') return Response.json({ version, commits: now.map(listed) })
        if (name.endsWith('/files')) return Response.json({ version: name, files: [] })
        if (world.holdsCounts) await new Promise<void>((done) => world.waiting.push(done))
        return Response.json({ ...listed(name.split('/')[1]), added: 1, removed: 2 })
      },
    },
    provider: { pkg: 'git', name: 'Git', addresses: [], projects: false, reviews: true, graph: false, discussions: false, commits: true, merging: false },
    address: 'https://git.example.com/1',
  }
  const counted = () => world.asked.filter((name) => /^commits\/\w+$/.test(name)).map((name) => name.split('/')[1])
  return { world, log: new CommitLog(at), counted }
}

const many = Array.from({ length: 12 }, (_, at) => `c${at + 1}`)

describe('counting the lines of the commits', () => {
  it('starts when the list opens, with the newest, a few at a time', async () => {
    const { world, log, counted } = provider(many)
    world.holdsCounts = true
    await log.load('1')
    await settle()
    expect(counted()).toEqual([])
    log.openList()
    expect(log.snapshot().oldestFirst).toHaveLength(12)
    expect(counted()).toEqual(['c12', 'c11', 'c10', 'c9'])
    world.waiting.shift()!()
    await settle()
    expect(counted()).toHaveLength(5)
    expect(log.snapshot().oldestFirst!.at(-1)).toMatchObject({ added: 1, removed: 2 })
  })

  it('stops when the list closes, and doesn’t count twice', async () => {
    const { world, log, counted } = provider(many)
    world.holdsCounts = true
    await log.load('1')
    const close = log.openList()
    close()
    world.holdsCounts = false
    world.waiting.forEach((done) => done())
    await settle()
    expect(counted()).toHaveLength(4)
    log.openList()
    await settle()
    expect(counted().sort()).toEqual([...many].sort())
  })

  it('gives up on a provider that fails, until the list opens again', async () => {
    const { world, log, counted } = provider(many)
    await log.load('1')
    world.failing = true
    const close = log.openList()
    await settle()
    expect(counted().length).toBeLessThan(8)
    close()
    world.failing = false
    log.openList()
    await settle()
    expect(log.snapshot().oldestFirst!.every(({ added }) => added === 1)).toBe(true)
  })

  it('keeps the counts in a new version, and counts what’s new', async () => {
    const { world, log, counted } = provider(['a', 'b'])
    await log.load('1')
    log.openList()
    await settle()
    world.ids = ['a', 'c']
    await log.load('2')
    await settle()
    expect(counted()).toEqual(['b', 'a', 'c'])
    expect(log.snapshot().oldestFirst!.map(({ id, added }) => [id, added])).toEqual([['a', 1], ['c', 1]])
  })
})

describe('the commits', () => {
  it('stay when a newer version can’t be read', async () => {
    const { world, log } = provider(['a'])
    await log.load('1')
    world.failing = true
    await log.load('2')
    expect(log.snapshot()).toMatchObject({ oldestFirst: [{ id: 'a' }], problem: { said: 'Down.' } })
  })

  it('are those of the version that was asked for last', async () => {
    const { world, log } = provider(['a'])
    const first = log.load('1')
    world.ids = ['b']
    const second = log.load('2')
    await Promise.all([second, first])
    expect(log.snapshot().oldestFirst!.map(({ id }) => id)).toEqual(['b'])
  })
})

describe('the files of a commit', () => {
  it('are asked for once, and again after a failure', async () => {
    const { world, log } = provider(['a'])
    world.failing = true
    await log.openFiles('a')
    expect(log.snapshot().files.get('a')).toMatchObject({ state: 'failed', problem: { said: 'Down.' } })
    world.failing = false
    await log.openFiles('a')
    await log.openFiles('a')
    expect(log.snapshot().files.get('a')).toMatchObject({ state: 'ready' })
    expect(world.asked).toEqual(['commits/a/files', 'commits/a/files'])
  })
})
