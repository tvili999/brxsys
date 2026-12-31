import { describe, expect, it } from 'vitest'
import type { Host } from './hosts'
import type { System } from './open'
import { Picker } from './picker'

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms))

function world() {
  const asked: string[] = []
  const answers = new Map<string, (search: string) => Response | Promise<Response>>()
  const system: System = {
    providers: async () => [],
    ask: async (_pkg, path) => {
      const query = new URL(path, 'http://system').searchParams
      asked.push(`${query.get('host')} ${query.get('search')}`)
      return answers.get(query.get('host')!)!(query.get('search') ?? '')
    },
  }
  const hosts = ['a', 'b'].map((name): Host => {
    const address = `https://${name}.example.com/`
    answers.set(address, (search) => Response.json({ projects: [{ name: `${name}-${search}`, group: '', url: `${address}x` }] }))
    return { address, provider: { pkg: 'git', name: 'Git', addresses: [address], projects: true, reviews: true, graph: false, discussions: false, commits: false, merging: false } }
  })
  const picker = new Picker(system)
  const names = () => picker.snapshot().hosts.map(({ projects }) => projects?.map(({ name }) => name) ?? null)
  return { asked, answers, hosts, picker, names }
}

describe('the projects to choose from', () => {
  it('come for each host by itself, with its own trouble', async () => {
    const { answers, hosts, picker, names } = world()
    answers.set(hosts[0].address, () => Response.json({ error: 'Connect.', connect: '/connect' }, { status: 403 }))
    answers.set(hosts[1].address, () => new Promise(() => {}))
    picker.showHosts(hosts)
    await wait(5)
    expect(picker.snapshot().hosts).toMatchObject([
      { isLoading: false, trouble: { kind: 'connect', page: '/pkg/git/connect' } },
      { isLoading: true, trouble: null },
    ])
    answers.set(hosts[0].address, () => Response.json({ projects: [{ name: 'shop', group: '', url: hosts[0].address + 'x' }] }))
    await picker.load(hosts[0].address)
    expect(names()).toEqual([['shop'], null])
  })

  it('are searched when the typing pauses, and a late answer doesn’t count', async () => {
    const { asked, answers, hosts, picker, names } = world()
    const works = answers.get(hosts[0].address)!
    answers.set(hosts[0].address, async (search) => {
      if (search === '') await wait(400)
      return works(search)
    })
    picker.showHosts(hosts)
    picker.search('s')
    picker.search('sh')
    await wait(500)
    expect(names()).toEqual([['a-sh'], ['b-sh']])
    expect(asked.filter((one) => one.endsWith(' s'))).toEqual([])
  })
})
