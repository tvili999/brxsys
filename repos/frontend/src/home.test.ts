import { describe, expect, it } from 'vitest'
import type { Favorite, Favorites } from './favorites'
import { Home, UNDO_MS } from './home'
import type { Numbers } from './numbers'
import type { System } from './open'

const ONE = 'https://one.example.com/'
const TWO = 'https://two.example.com/'
const settle = () => new Promise((done) => setTimeout(done, 5))
const named = (address: string) => ({ address, name: address.split('/').at(-1)!, group: 'example' })

type Behaviour = (address: string) => Response | Promise<Response>

function world(...addresses: string[]) {
  const saved: Favorite[] = addresses.map((address, at) => ({ ...named(address), addedAt: at + 1 }))
  const world = {
    saved,
    kept: new Map<string, Numbers>(),
    asked: [] as string[],
    savesFail: false,
    now: 1_000_000,
    waiting: [] as (() => void)[],
    providers: { git: [ONE, TWO] } as Record<string, string[] | null>,
    behave: { [ONE]: answer, [TWO]: answer } as Record<string, Behaviour>,
  }
  function answer(address: string): Response {
    return Response.json({ ...named(address), url: address, open_reviews: 3 })
  }
  const system: System = {
    providers: async () => Object.keys(world.providers),
    ask: async (pkg, path, _timeout, _change, signal) => {
      const own = world.providers[pkg]
      if (!own) return new Response('stopped', { status: 502 })
      if (path.endsWith('/provider')) return Response.json({ name: pkg, addresses: own, projects: true })
      const address = new URL(path, 'http://system').searchParams.get('url')!
      world.asked.push(address)
      const host = own.find((start) => address.startsWith(start))!
      return Promise.race([
        world.behave[host](address),
        new Promise<never>((_, fail) => signal?.addEventListener('abort', () => fail(signal.reason))),
      ])
    },
  }
  const write = async (change: () => void) => {
    if (world.savesFail) throw new Error('down')
    change()
  }
  const drop = (address: string) => (world.saved = world.saved.filter((favorite) => favorite.address !== address))
  const favorites: Favorites = {
    list: async () => [...world.saved].sort((a, b) => a.addedAt - b.addedAt),
    async add(project, addedAt) {
      const favorite = { ...named(project.address), addedAt: addedAt ?? world.now }
      await write(() => {
        drop(project.address)
        world.saved.push(favorite)
      })
      return favorite
    },
    follow: (from, project) =>
      write(() => {
        const favorite = world.saved.find(({ address }) => address === from)
        drop(project.address)
        if (favorite) Object.assign(favorite, named(project.address))
      }),
    remove: (address) => write(() => void drop(address)),
  }
  const time = { now: () => world.now, wait: () => new Promise<void>((done) => world.waiting.push(done)) }
  const numbers = { read: () => new Map(world.kept), keep: (all: ReadonlyMap<string, Numbers>) => void (world.kept = new Map(all)) }
  const home = new Home(system, favorites, () => numbers, time)
  const shown = () => home.snapshot().favorites?.map(({ name }) => name)
  return { world, home, shown }
}

describe('the favorites', () => {
  it('have the numbers from the last time until the new ones come', async () => {
    const { world: git, home } = world(`${ONE}a`)
    git.kept.set(`${ONE}a`, { openReviews: 7, activeAt: null })
    git.behave[ONE] = () => new Promise(() => {})
    const close = home.open()
    await settle()
    expect(home.snapshot().numbers.get(`${ONE}a`)?.openReviews).toBe(7)
    close()
    git.behave[ONE] = (address) => Response.json({ ...named(address), url: address, open_reviews: 3 })
    home.open()
    await settle()
    expect(home.snapshot().numbers.get(`${ONE}a`)?.openReviews).toBe(3)
    expect(git.kept.get(`${ONE}a`)?.openReviews).toBe(3)
  })

  it('of one host are shown while another one is down', async () => {
    const { world: git, home, shown } = world(`${ONE}a`, `${TWO}b`, `${ONE}c`, `${ONE}d`, `${ONE}e`, `${ONE}f`)
    git.behave[ONE] = () => Response.json({ error: 'It’s down.' }, { status: 502 })
    home.open()
    await settle()
    expect(shown()).toEqual(['a', 'b', 'c', 'd', 'e', 'f'])
    expect(home.snapshot().numbers.get(`${TWO}b`)?.openReviews).toBe(3)
    expect(home.snapshot().hostTroubles.get(ONE)).toEqual({ kind: 'unreachable', said: 'It’s down.' })
    expect(home.snapshot().hostTroubles.has(TWO)).toBe(false)
    expect(git.asked.filter((address) => address.startsWith(ONE)).length).toBeLessThanOrEqual(2)
  })

  it('don’t wait for a host that never answers', async () => {
    const many = Array.from({ length: 10 }, (_, at) => `${ONE}p${at}`)
    const { world: git, home } = world(...many, `${TWO}b`)
    git.behave[ONE] = () => new Promise(() => {})
    home.open()
    await settle()
    expect(home.snapshot().numbers.get(`${TWO}b`)?.openReviews).toBe(3)
    expect(git.asked).toHaveLength(3)
  })

  it('are all asked for again when their host is back', async () => {
    const { world: git, home } = world(`${ONE}a`, `${ONE}b`, `${ONE}c`)
    const works = git.behave[ONE]
    git.behave[ONE] = () => new Response('<html>', { status: 502 })
    home.open()
    await settle()
    git.behave[ONE] = works
    home.lookAgain()
    await settle()
    expect(home.snapshot().hostTroubles.size).toBe(0)
    expect(home.snapshot().numbers.size).toBe(3)
  })

  it('say so when they’re gone, by themselves', async () => {
    const { world: git, home } = world(`${ONE}a`, `${ONE}b`)
    const works = git.behave[ONE]
    git.behave[ONE] = (address) => (address.endsWith('/a') ? Response.json({ error: 'Not there.' }, { status: 404 }) : works(address))
    home.open()
    await settle()
    expect(home.snapshot().projectTroubles.get(`${ONE}a`)).toEqual({ kind: 'missing', said: 'Not there.' })
    expect(home.snapshot().numbers.has(`${ONE}b`)).toBe(true)
  })

  it('follow a renamed project, also to one that’s there already', async () => {
    const { world: git, home, shown } = world(`${ONE}old`, `${ONE}b`, `${ONE}new`)
    git.behave[ONE] = (address) => {
      const url = address.replace('old', 'new')
      return Response.json({ ...named(url), url, open_reviews: 1 })
    }
    home.open()
    await settle()
    expect(shown()).toEqual(['new', 'b'])
    expect(git.saved.map(({ name }) => name).sort()).toEqual(['b', 'new'])
    expect(home.snapshot().numbers.get(`${ONE}new`)?.openReviews).toBe(1)
  })

  it('follow one that was found renamed on its own page, without asking for any', async () => {
    const { world: git, home, shown } = world(`${ONE}old`, `${ONE}b`)
    await home.refresh()
    home.meet(`${ONE}old`, { ...named(`${ONE}new`), openReviews: 1, activeAt: null })
    home.meet(`${ONE}other`, { ...named(`${ONE}another`), openReviews: 1, activeAt: null })
    await settle()
    expect(shown()).toEqual(['new', 'b'])
    expect(git.saved.map(({ name }) => name).sort()).toEqual(['b', 'new'])
    expect(git.asked).toEqual([])
  })

  it('aren’t asked for again while they’re fresh', async () => {
    const { world: git, home } = world(`${ONE}a`)
    home.open()
    await settle()
    home.lookAgain()
    await settle()
    expect(git.asked).toHaveLength(1)
    git.now += 10 * 60_000
    home.lookAgain()
    await settle()
    expect(git.asked).toHaveLength(2)
  })
})

describe('changing the favorites', () => {
  it('adds at the end, and gives one that was removed its place back', async () => {
    const { world: git, home, shown } = world(`${ONE}a`, `${ONE}b`)
    home.open()
    await settle()
    home.toggle(named(`${TWO}c`))
    home.toggle(named(`${ONE}a`))
    expect(shown()).toEqual(['b', 'c'])
    expect(home.snapshot().removed.map(({ name }) => name)).toEqual(['a'])
    home.toggle(named(`${ONE}a`))
    expect(shown()).toEqual(['a', 'b', 'c'])
    expect(home.snapshot().removed).toEqual([])
    await settle()
    expect(git.saved.sort((x, y) => x.addedAt - y.addedAt).map(({ name }) => name)).toEqual(['a', 'b', 'c'])
  })

  it('can be undone only for a while', async () => {
    const { world: git, home, shown } = world(`${ONE}a`, `${ONE}b`)
    home.open()
    await settle()
    home.toggle(named(`${ONE}a`))
    git.now += UNDO_MS
    git.waiting.forEach((done) => done())
    await settle()
    expect(home.snapshot().removed).toEqual([])
    home.toggle(named(`${ONE}a`))
    expect(shown()).toEqual(['b', 'a'])
  })

  it('isn’t undone by a list that was asked for before', async () => {
    const { home, shown } = world(`${ONE}a`)
    home.open()
    await settle()
    const reading = home.refresh()
    await Promise.resolve()
    home.toggle(named(`${ONE}b`))
    await reading
    expect(shown()).toEqual(['a', 'b'])
  })

  it('takes what another tab changed', async () => {
    const { world: git, home, shown } = world(`${ONE}a`, `${ONE}b`)
    home.open()
    await settle()
    git.saved = git.saved.filter(({ name }) => name !== 'a')
    home.toggle(named(`${ONE}c`))
    home.lookAgain()
    await settle()
    expect(shown()).toEqual(['b', 'c'])
  })

  it('shows what’s really kept when a change wasn’t saved', async () => {
    const { world: git, home, shown } = world(`${ONE}a`)
    home.open()
    await settle()
    git.savesFail = true
    home.toggle(named(`${ONE}a`))
    await settle()
    expect(shown()).toEqual(['a'])
    expect(home.snapshot()).toMatchObject({ isUnsaved: true, removed: [] })
  })
})

describe('the hosts', () => {
  it('are known without the providers that don’t answer', async () => {
    const { world: git, home } = world(`${ONE}a`)
    git.providers.other = null
    home.open()
    await settle()
    expect(home.snapshot()).toMatchObject({ silent: ['other'], isLookingForHosts: false })
    expect(home.hostOf(`${ONE}a`)?.address).toBe(ONE)
    expect(home.hostOf('https://three.example.com/a')).toBe(null)
  })
})
