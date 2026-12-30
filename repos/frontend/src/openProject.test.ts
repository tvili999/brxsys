import { describe, expect, it } from 'vitest'
import type { Known, System } from './open'
import { OpenProject } from './openProject'

const address = 'https://git.example.com/example/shop'
const settle = () => new Promise((done) => setTimeout(done, 5))
const known: Known = { pkg: 'git', name: 'Git', addresses: ['https://git.example.com/'], projects: true, reviews: true, graph: false, discussions: false, commits: false, merging: false }

function world(provider: Partial<Known> = {}, guessed: Known | null = null) {
  const world = { packages: ['git'] as string[] | null, asked: [] as string[], projectStatus: 200 }
  const system: System = {
    providers: async () => world.packages,
    ask: async (_pkg, path) => {
      const what = /v1\/(\w+)/.exec(path)![1]
      world.asked.push(what)
      if (what === 'provider') return Response.json({ ...known, ...provider })
      if (what === 'reviews') return Response.json({ reviews: [] })
      return Response.json({ error: 'No.', name: 'shop', group: 'example', url: address, open_reviews: 4 }, { status: world.projectStatus })
    },
  }
  const project = new OpenProject(system, address, () => guessed, () => {})
  return { world, project }
}

describe('an open project', () => {
  it('is found by its address, also when it’s no favorite', async () => {
    const { project } = world()
    project.open()
    await settle()
    expect(project.snapshot()).toMatchObject({ provider: { pkg: 'git' }, problem: null, project: { name: 'shop', openReviews: 4 } })
    expect(project.snapshot().list).not.toBeNull()
  })

  it('doesn’t look for a provider that’s known', async () => {
    const { world: git, project } = world({}, known)
    project.open()
    await settle()
    expect(git.asked).toEqual(['project'])
  })

  it('keeps its list, and what’s known of it, while it’s away', async () => {
    const { world: git, project } = world()
    const close = project.open()
    await settle()
    const { list } = project.snapshot()
    close()
    git.projectStatus = 502
    project.open()
    await settle()
    expect(project.snapshot().list).toBe(list)
    expect(project.snapshot().project?.name).toBe('shop')
  })

  it('has a list also when only the project itself doesn’t answer', async () => {
    const { world: git, project } = world()
    git.projectStatus = 502
    project.open()
    await settle()
    expect(project.snapshot()).toMatchObject({ problem: null, project: null })
    expect(project.snapshot().list).not.toBeNull()
  })

  it('has none where the provider can’t list them', async () => {
    const { project } = world({ reviews: false })
    project.open()
    await settle()
    expect(project.snapshot()).toMatchObject({ list: null, project: { name: 'shop' } })
  })

  it('has a graph where the provider can give one, and asks only for the view that’s shown', async () => {
    const { world: git, project } = world({ graph: true })
    project.open()
    await settle()
    expect(project.snapshot().graph).not.toBeNull()
    git.asked = []
    await project.lookAgain('reviews')
    expect(git.asked).toEqual(['project', 'reviews'])
    git.asked = []
    await project.lookAgain('graph')
    expect(git.asked).not.toContain('list')
    expect(git.asked.slice(0, 1)).toEqual(['project'])
    const without = world()
    without.project.open()
    await settle()
    expect(without.project.snapshot().graph).toBeNull()
  })

  it('says when there’s no provider, and looks again', async () => {
    const { world: git, project } = world()
    git.packages = []
    project.open()
    await settle()
    expect(project.snapshot().problem).toEqual({ kind: 'no-provider', host: 'git.example.com', silent: [] })
    git.packages = ['git']
    await project.lookAgain('reviews')
    expect(project.snapshot()).toMatchObject({ problem: null, project: { name: 'shop' } })
    git.packages = null
    const other = world()
    other.world.packages = null
    other.project.open()
    await settle()
    expect(other.project.snapshot().problem).toEqual({ kind: 'signed-out' })
  })
})
