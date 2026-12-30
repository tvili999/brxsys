import { describe, expect, it } from 'vitest'
import { favoritesOf } from './favorites'
import { hostName, hostOf, hostsOf } from './hosts'
import { lastNumbers } from './numbers'
import type { Known } from './open'
import { nameOf, plainAddress, readProject, readProjects } from './projects'
import { storage } from './storage.testing'

const url = 'https://git.example.com/example/shop'

describe('a project', () => {
  it('has one address', () => {
    for (const same of [url, `${url}/`, ` ${url}?x=1#y`, url.replace('git', 'GIT')]) expect(plainAddress(same)).toBe(url)
    for (const wrong of ['', 'example/shop', 'https://git.example.com/', 'javascript:alert(1)']) expect(plainAddress(wrong)).toBe(null)
  })

  it('has a name before its host says one', () => {
    expect(nameOf(`${url}/`)).toBe('shop')
    expect(nameOf('shop')).toBe('shop')
  })

  it('is read without what isn’t known', () => {
    const plain = { name: 'shop', group: 'example', url }
    expect(readProject(plain)).toEqual({ address: url, name: 'shop', group: 'example', openReviews: null, activeAt: null })
    expect(readProject({ ...plain, open_reviews: 0, active_at: 'lately' })).toMatchObject({ openReviews: 0, activeAt: null })
    for (const wrong of [{ ...plain, url: 'javascript:alert(1)' }, { ...plain, name: ' ' }, null]) expect(() => readProject(wrong)).toThrow()
    expect(readProjects({ projects: [plain, plain], more: true })).toMatchObject({ projects: [{ address: url }], more: true })
  })
})

describe('the hosts', () => {
  const known = (pkg: string, projects: boolean, ...addresses: string[]): Known => ({ pkg, name: pkg, addresses, projects, reviews: true, graph: false, discussions: false, commits: false, merging: false })

  it('are those of the providers that have projects, each once', () => {
    const all = [known('b', true, 'https://b.example.com/', 'https://a.example.com/git/'), known('c', true, 'https://b.example.com/'), known('d', false, 'https://d.example.com/')]
    expect(hostsOf(all).map(({ address, provider }) => [hostName(address), provider.pkg])).toEqual([
      ['a.example.com/git', 'b'],
      ['b.example.com', 'b'],
    ])
  })

  it('of a project is the one that fits the most', () => {
    const both = known('b', true, 'https://b.example.com/', 'https://b.example.com/inner/')
    expect(hostOf('https://b.example.com/inner/a/b', [both])?.address).toBe('https://b.example.com/inner/')
    expect(hostOf('https://b.example.com/a/b', [both])?.address).toBe('https://b.example.com/')
    expect(hostOf(`https://b.example.com/${'a'.repeat(2000)}`, [both])).toBe(null)
    expect(hostOf('https://d.example.com/a/b', [known('d', false, 'https://d.example.com/')])).toBe(null)
  })
})

describe('the last numbers', () => {
  it('are each user’s own', () => {
    const kept = storage()
    lastNumbers(kept, 1).keep(new Map([[url, { openReviews: 3, activeAt: null }]]))
    expect(lastNumbers(kept, 1).read().get(url)?.openReviews).toBe(3)
    expect(lastNumbers(kept, 2).read().size).toBe(0)
  })

  it('can do without the browser’s storage', () => {
    const kept = storage()
    kept.room = 0
    lastNumbers(kept, 1).keep(new Map([[url, { openReviews: 3, activeAt: null }]]))
    expect(lastNumbers(null, 1).read().size).toBe(0)
    kept.all.set('brxsys.repos.projects.1', '[["a"],3,["b",{"openReviews":"x"}]]')
    expect(lastNumbers(kept, 1).read().size).toBe(0)
  })
})

describe('the saved favorites', () => {
  it('are changed one at a time', async () => {
    const sent: [string, string, unknown][] = []
    const favorites = favoritesOf(async (path, init) => {
      sent.push([init!.method!, path, init!.body && JSON.parse(init!.body as string)])
      return path.endsWith('/known') ? new Response('{}', { status: 404 }) : Response.json({ address: url, name: 'shop', group: 'example', added_at: 5 })
    })
    const shop = { address: url, name: 'shop', group: 'example' }
    expect(await favorites.add(shop, null)).toEqual({ ...shop, addedAt: 5 })
    await favorites.follow(url, shop)
    await favorites.remove(url)
    expect(sent).toEqual([
      ['PUT', 'api/favorites', { ...shop, added_at: null }],
      ['PUT', 'api/favorites/known', { ...shop, from: url }],
      ['DELETE', `api/favorites?address=${encodeURIComponent(url)}`, undefined],
    ])
  })

  it('fail when the answer is an error', async () => {
    await expect(favoritesOf(async () => new Response('', { status: 502 })).remove(url)).rejects.toThrow()
  })
})
