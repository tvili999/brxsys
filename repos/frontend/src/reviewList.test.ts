import { describe, expect, it } from 'vitest'
import type { Known, System } from './open'
import { ReviewList } from './reviewList'
import { EVERY_OPEN_ONE, readReviewPage } from './reviews'

const PROJECT = 'https://git.example.com/example/shop'
const PER_PAGE = 2
const provider: Known = { pkg: 'git', name: 'Git', addresses: [], projects: true, reviews: true, graph: false, discussions: false, commits: false, merging: false }
const listed = (number: number) => ({
  title: `Change ${number}`,
  number: `!${number}`,
  state: 'open',
  author: 'Anna',
  source_branch: 'a',
  target_branch: 'main',
  url: `${PROJECT}/-/merge_requests/${number}`,
  updated_at: '2026-05-04T09:30:00Z',
})
const settle = () => new Promise((done) => setTimeout(done, 5))

function world(...numbers: number[]) {
  const world = {
    numbers,
    asked: [] as string[],
    listed: [] as string[][],
    before: async (_query: URLSearchParams): Promise<Response | void> => {},
  }
  const system: System = {
    providers: async () => ['git'],
    ask: async (_pkg, path) => {
      const query = new URL(path, 'http://system').searchParams
      world.asked.push(['state', 'search', 'page'].map((name) => query.get(name) ?? '').join('/'))
      const instead = await world.before(query)
      if (instead) return instead
      const from = Number(query.get('page') ?? 0)
      const next = from + PER_PAGE
      return Response.json({ reviews: world.numbers.slice(from, next).map(listed), next: next < world.numbers.length ? String(next) : undefined })
    },
  }
  const list = new ReviewList(system, provider, PROJECT, (addresses) => void world.listed.push(addresses))
  const shown = () => list.snapshot().reviews?.map(({ number }) => number)
  return { world, list, shown }
}

const down = async () => Response.json({ error: 'It’s down.' }, { status: 502 })

describe('a page of merge requests', () => {
  it('is read without what isn’t known', () => {
    const { reviews, next } = readReviewPage({ reviews: [listed(1), { ...listed(2), updated_at: 'lately', comments: 3 }, listed(1)] })
    expect(next).toBeNull()
    expect(reviews.map(({ updatedAt, comments }) => [updatedAt, comments])).toEqual([
      ['2026-05-04T09:30:00Z', null],
      [null, 3],
    ])
  })

  it('has only links that lead to a page', () => {
    for (const wrong of [{ url: 'javascript:alert(1)' }, { state: 'lost' }, { title: 1 }]) {
      expect(() => readReviewPage({ reviews: [{ ...listed(1), ...wrong }] })).toThrow()
    }
    expect(() => readReviewPage({ reviews: null })).toThrow()
  })
})

describe('the list', () => {
  it('goes on page by page, each merge request once', async () => {
    const { world: git, list, shown } = world(5, 4, 3, 2, 1)
    list.open(EVERY_OPEN_ONE)
    await settle()
    expect(shown()).toEqual(['!5', '!4'])
    git.numbers = [6, 5, 4, 3, 2, 1]
    await list.addMore()
    expect(shown()).toEqual(['!5', '!4', '!3'])
    void list.addMore()
    void list.addMore()
    await settle()
    expect(shown()).toEqual(['!5', '!4', '!3', '!2', '!1'])
    await list.addMore()
    expect(git.asked).toEqual(['open//', 'open//2', 'open//4'])
    expect(git.listed.map((addresses) => addresses.length)).toEqual([2, 2, 2])
  })

  it('is brought up to date with as many pages as are shown', async () => {
    const { world: git, list, shown } = world(5, 4, 3, 2, 1)
    list.open(EVERY_OPEN_ONE)
    await settle()
    await list.addMore()
    git.numbers = [3, 6, 5, 2, 1]
    git.asked = []
    await list.refresh()
    expect(git.asked).toEqual(['open//', 'open//2'])
    expect(shown()).toEqual(['!3', '!6', '!5', '!2'])
    git.numbers = [3]
    await list.refresh()
    expect(shown()).toEqual(['!3'])
    expect(list.snapshot().next).toBeNull()
  })

  it('stays when it can’t be brought up to date', async () => {
    const { world: git, list, shown } = world(1)
    list.open(EVERY_OPEN_ONE)
    await settle()
    const works = git.before
    git.before = down
    await list.refresh()
    expect(shown()).toEqual(['!1'])
    expect(list.snapshot().trouble).toEqual({ kind: 'unreachable', said: 'It’s down.' })
    git.before = works
    await list.refresh()
    expect(list.snapshot().trouble).toBeNull()
  })

  it('says why there’s none, and asks again by itself', async () => {
    const { world: git, list, shown } = world(1)
    const works = git.before
    git.before = down
    list.open(EVERY_OPEN_ONE)
    await settle()
    expect(list.snapshot()).toMatchObject({ reviews: null, step: null, trouble: { kind: 'unreachable' } })
    git.before = works
    await list.refresh()
    expect(shown()).toEqual(['!1'])
  })

  it('waits for the user where an account has to be connected', async () => {
    const { world: git, list } = world(1)
    git.before = async () => Response.json({ error: 'Connect.', connect: '/connect' }, { status: 403 })
    list.open(EVERY_OPEN_ONE)
    await settle()
    await list.refresh()
    expect(git.asked).toHaveLength(1)
    expect(list.snapshot().trouble).toMatchObject({ kind: 'connect', page: '/pkg/git/connect' })
  })

  it('takes only the answer for what was asked last', async () => {
    const { world: git, list, shown } = world(1)
    git.before = async (query) => {
      if (query.get('state') !== 'merged') return
      await settle()
      await settle()
      return Response.json({ reviews: [listed(9)] })
    }
    list.open(EVERY_OPEN_ONE)
    await settle()
    list.filterBy({ state: 'merged', search: '' })
    expect(list.snapshot()).toMatchObject({ step: 'loading', reviews: [{ number: '!1' }] })
    list.filterBy({ state: 'open', search: 'a & b' })
    await new Promise((done) => setTimeout(done, 30))
    expect(shown()).toEqual(['!1'])
    expect(git.asked).toEqual(['open//', 'merged//', 'open/a & b/'])
  })

  it('can fail to go on and still be there', async () => {
    const { world: git, list, shown } = world(3, 2, 1)
    list.open(EVERY_OPEN_ONE)
    await settle()
    git.before = down
    await list.addMore()
    expect(shown()).toEqual(['!3', '!2'])
    expect(list.snapshot()).toMatchObject({ step: null, trouble: null, addingTrouble: { kind: 'unreachable' } })
  })

  it('is as it was when it’s opened again', async () => {
    const { list, shown } = world(4, 3, 2, 1)
    const close = list.open(EVERY_OPEN_ONE)
    await settle()
    await list.addMore()
    close()
    list.open(EVERY_OPEN_ONE)
    expect(shown()).toHaveLength(4)
    await settle()
    expect(shown()).toHaveLength(4)
  })
})
