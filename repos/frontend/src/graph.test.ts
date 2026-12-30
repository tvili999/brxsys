import { describe, expect, it } from 'vitest'
import { Graph } from './graph'
import type { Known, System } from './open'
import { ProjectCommits } from './projectCommits'

const PROJECT = 'https://git.example.com/example/shop'
const PER_PAGE = 3
const provider: Known = { pkg: 'git', name: 'Git', addresses: [], projects: true, reviews: true, graph: true, discussions: false, commits: true, merging: false }
const settle = () => new Promise((done) => setTimeout(done, 5))

const review = (branch: string, more = {}) => ({
  title: branch,
  number: `!${branch}`,
  state: 'open',
  author: 'Anna',
  source_branch: branch,
  target_branch: 'main',
  url: `${PROJECT}/-/merge_requests/${branch}`,
  ...more,
})

function world(branches: Record<string, string>, ...lines: string[]) {
  const world = {
    branches,
    lines,
    reviews: [] as object[],
    asked: [] as string[],
    before: async (_what: string, _query: URLSearchParams): Promise<Response | void> => {},
  }
  const system: System = {
    providers: async () => ['git'],
    async ask(_pkg, path) {
      const { pathname, searchParams: query } = new URL(path, 'http://system')
      const what = pathname.replace('/review/v1/', '')
      if (what !== 'reviews') world.asked.push([what.replace('project/', ''), query.get('from'), query.get('page')].filter(Boolean).join(' '))
      const instead = await world.before(what, query)
      if (instead) return instead
      if (what === 'reviews') return Response.json({ reviews: world.reviews })
      if (what === 'project/refs') {
        const named = Object.entries(world.branches).map(([name, commit]) => ({ name, commit }))
        return Response.json({ default_branch: 'main', branches: named, tags: [] })
      }
      if (what !== 'project/commits') return Response.json({ version: 'x', files: [] })
      const [from, after] = (query.get('page') ?? '0').split('-')
      const start = Number(from)
      if (start > 0 && world.lines[start - 1] !== after) return Response.json({ error: 'Others.', outdated: true }, { status: 409 })
      const end = start + PER_PAGE
      const commits = world.lines.slice(start, end).map((line) => {
        const [id, ...parents] = line.split(' ')
        return { id, parents, author: 'Anna', created_at: '', message: id, url: `${PROJECT}/-/commit/${id}` }
      })
      return Response.json({ commits, next: end < world.lines.length ? `${end}-${world.lines[end - 1]}` : undefined })
    },
  }
  const graph = new Graph(system, provider, PROJECT, new ProjectCommits({ system, provider, address: PROJECT }))
  const shown = () => graph.snapshot().rows?.map(({ commit }) => commit.id).join(' ')
  return { world, graph, shown }
}

const LINE = ['m7 m6', 'm6 m5', 'm5 m4', 'm4 m3', 'm3 m2', 'm2 m1', 'm1']
const down = async () => Response.json({ error: 'It’s down.' }, { status: 502 })

describe('the graph', () => {
  it('goes on page by page', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE)
    graph.open(null)
    await settle()
    expect(shown()).toBe('m7 m6 m5')
    void graph.addMore()
    void graph.addMore()
    await settle()
    await graph.addMore()
    expect(shown()).toBe('m7 m6 m5 m4 m3 m2 m1')
    expect(graph.snapshot().next).toBeNull()
    await graph.addMore()
    expect(git.asked).toEqual(['refs', 'commits', 'commits 3-m5 m4', 'commits 6-m2 m1'])
  })

  it('has nothing twice and nothing left out when someone pushes in between', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE)
    graph.open(null)
    await settle()
    git.lines = ['m8 m7', 'a1 m3', ...LINE]
    git.branches = { main: 'm8', a: 'a1' }
    await graph.addMore()
    expect(shown()).toBe('m8 a1 m7 m6 m5 m4')
    git.lines = LINE.slice(1)
    git.branches = { main: 'm6' }
    await graph.addMore()
    expect(shown()).toBe('m6 m5 m4 m3 m2 m1')
  })

  it('looks once more when the end came and something is missing', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE.slice(0, 4), 'm1')
    graph.open(null)
    await settle()
    git.before = async (what) => {
      if (what === 'project/refs') git.lines = LINE
    }
    await graph.addMore()
    expect(shown()).toBe('m7 m6 m5 m4 m3 m2')
    git.lines = [...LINE.slice(0, 6), 'x']
    git.before = async () => {}
    await graph.addMore()
    expect(graph.snapshot()).toMatchObject({ step: null, next: null })
  })

  it('leaves out commits that are on no branch, also when they fill a page', async () => {
    const { graph, shown } = world({ main: 'm2' }, 't3 m2', 't2 m2', 't1 m2', 'm2 m1', 'm1', 't0')
    graph.open(null)
    await settle()
    expect(shown()).toBe('')
    expect(graph.snapshot().next).not.toBeNull()
    await graph.addMore()
    expect(shown()).toBe('m2 m1')
    expect(graph.snapshot().next).toBeNull()
  })

  it('can be of an empty repository', async () => {
    const { world: git, graph } = world({})
    graph.open(null)
    await settle()
    expect(graph.snapshot()).toMatchObject({ rows: [], next: null, step: null, trouble: null })
    expect(git.asked).toEqual(['refs'])
  })

  it('can be of one branch, by its commit', async () => {
    const { world: git, graph, shown } = world({ main: 'm7', a: 'm3' }, ...LINE)
    graph.open(null)
    await settle()
    git.lines = LINE.slice(4)
    git.asked = []
    graph.pick('a')
    await settle()
    expect(shown()).toBe('m3 m2 m1')
    expect(git.asked).toEqual(['refs', 'commits m3'])
    graph.pick('gone')
    await settle()
    expect(graph.snapshot().rows).toEqual([])
  })
})

describe('bringing the graph up to date', () => {
  it('asks for the commits only when a branch moved', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE)
    graph.open(null)
    await settle()
    git.asked = []
    await graph.refresh()
    expect(git.asked).toEqual(['refs'])
    git.lines = ['m8 m7', ...LINE]
    git.branches = { main: 'm8' }
    await graph.refresh()
    expect(shown()).toBe('m8 m7 m6 m5 m4 m3')
  })

  it('keeps the open commit, until it’s gone', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE)
    graph.open(null)
    await settle()
    graph.toggle('m7')
    git.lines = ['m8 m7', ...LINE]
    git.branches = { main: 'm8' }
    await graph.refresh()
    expect(graph.snapshot().opened).toBe('m7')
    git.lines = ['n7 m6', ...LINE.slice(1)]
    git.branches = { main: 'n7' }
    await graph.refresh()
    expect(shown()).toBe('n7 m6 m5 m4 m3 m2')
    expect(graph.snapshot().opened).toBeNull()
  })

  it('reads again while the list changes under it, but not forever', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE)
    graph.open(null)
    await settle()
    await graph.addMore()
    let changes = 1
    const outdated = async (what: string, query: URLSearchParams) => {
      if (what === 'project/commits' && query.has('page') && changes-- > 0) return Response.json({ error: 'Others.', outdated: true }, { status: 409 })
    }
    git.before = outdated
    git.branches = { main: 'm7', a: 'm1' }
    await graph.refresh()
    expect(shown()).toBe('m7 m6 m5 m4 m3 m2')
    expect(graph.snapshot().trouble).toBeNull()
    changes = Infinity
    git.branches = { main: 'm7' }
    git.asked = []
    await graph.refresh()
    expect(git.asked.filter((asked) => asked.includes('-'))).toHaveLength(3)
    expect(graph.snapshot()).toMatchObject({ step: null, trouble: { kind: 'outdated' } })
    expect(shown()).toBe('m7 m6 m5 m4 m3 m2')
  })

  it('stays when that fails, and says why', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE)
    graph.open(null)
    await settle()
    git.before = down
    await graph.refresh()
    expect(graph.snapshot().trouble).toEqual({ kind: 'unreachable', said: 'It’s down.' })
    await graph.addMore()
    expect(graph.snapshot().addingTrouble).toMatchObject({ kind: 'unreachable' })
    expect(shown()).toBe('m7 m6 m5')
  })

  it('starts by itself after it couldn’t be loaded', async () => {
    const { world: git, graph, shown } = world({ main: 'm7' }, ...LINE)
    const works = git.before
    git.before = down
    graph.open(null)
    await settle()
    expect(graph.snapshot()).toMatchObject({ rows: null, trouble: { kind: 'unreachable' } })
    git.before = works
    await graph.refresh()
    expect(shown()).toBe('m7 m6 m5')
  })
})

describe('a search', () => {
  it('goes on in the commits that are loaded later', async () => {
    const { graph } = world({ main: 'm7' }, ...LINE)
    graph.open(null)
    await settle()
    graph.searchFor('m')
    graph.stepToMatch(1)
    await graph.addMore()
    expect(graph.snapshot().search).toMatchObject({ text: 'm', current: 'm6', matches: { length: 6 } })
  })
})

describe('the merge requests of the branches', () => {
  it('are there with the first of each, but not from forks', async () => {
    const { world: git, graph } = world({ main: 'm7' }, ...LINE)
    git.reviews = [review('a'), review('a', { url: `${PROJECT}/2` }), review('main', { from_fork: true })]
    graph.open(null)
    await settle()
    expect([...graph.snapshot().reviews].map(([branch, { number }]) => [branch, number])).toEqual([['a', '!a']])
  })
})
