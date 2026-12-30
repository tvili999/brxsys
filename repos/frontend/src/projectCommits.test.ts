import { describe, expect, it } from 'vitest'
import type { At } from './discussions'
import { ProjectCommits } from './projectCommits'

const commit = { id: 'a', parents: [], author: 'Anna', created_at: '', message: 'One', url: 'https://git.example.com/a' }

function world() {
  const world = { asked: [] as string[], isDown: false }
  const at: At = {
    system: {
      providers: async () => [],
      async ask(_, path) {
        world.asked.push(path.split('?')[0].replace('/review/v1/project/commits/', ''))
        if (world.isDown) return Response.json({ error: 'Down.' }, { status: 502 })
        return Response.json(path.includes('/files') ? { version: 'a', files: [] } : commit)
      },
    },
    provider: { pkg: 'git', name: 'Git', addresses: [], projects: true, reviews: true, graph: true, discussions: false, commits: true, merging: false },
    address: 'https://git.example.com/example/shop',
  }
  return { world, commits: new ProjectCommits(at) }
}

describe('a project’s commits', () => {
  it('are asked for once, with their files', async () => {
    const { world: git, commits } = world()
    void commits.open('a')
    await commits.open('a')
    await new Promise((done) => setTimeout(done, 5))
    expect(git.asked.sort()).toEqual(['a', 'a/files'])
    expect(commits.snapshot().commits.get('a')).toMatchObject({ state: 'ready', commit: { message: 'One' } })
  })

  it('aren’t asked for when the graph has them', async () => {
    const { world: git, commits } = world()
    commits.know({ ...commit, added: null, removed: null })
    await commits.open('a')
    expect(git.asked).toEqual(['a/files'])
  })

  it('are asked for again after a failure', async () => {
    const { world: git, commits } = world()
    git.isDown = true
    await commits.open('a')
    expect(commits.snapshot().commits.get('a')).toMatchObject({ state: 'failed', problem: { said: 'Down.' } })
    git.isDown = false
    await commits.open('a')
    expect(commits.snapshot().commits.get('a')?.state).toBe('ready')
  })
})
