import { describe, expect, it } from 'vitest'
import type { At, Discussion, Place } from './discussions'
import { Drafts, type Draft } from './drafts'
import { statusOf, Talk, type Clock } from './talk'

const place = (line: number): Place => ({ version: '1', old_path: 'a', new_path: 'a', lines: { start: { side: 'new', line }, end: { side: 'new', line } } })
/** Until what can go on has done so. */
const settle = () => new Promise((done) => setTimeout(done, 5))
const lost = () => Promise.reject(new TypeError('Failed to fetch'))
const refused = (error: string, status = 403) => async () => Response.json({ error }, { status })
type Behaviour = (done: () => unknown) => Promise<Response>

/** A provider that saves comments. What `next` has in it happens to the next calls that change something. */
function provider() {
  const world = {
    all: [] as Discussion[],
    next: [] as Behaviour[],
    /** Whether the discussions can be read. */
    reads: true,
    writes: 0,
    waited: [] as number[],
    /** Happens while the viewer waits. */
    meanwhile: () => {},
    seen: () => Promise.resolve(),
    asked: 0,
  }
  let last = 0
  const add = (body: string, where: Place | null, mine = true) => {
    const comment = { id: `${++last}`, author: 'Anna', mine, body, created_at: '' }
    world.all.push({ id: `t${last}`, place: where, outdated: false, resolvable: true, resolved: false, comments: [comment] })
    return world.all.at(-1)!
  }
  const change = (method: string, path: string, body: { body: string; place?: Place; resolved: boolean }) => {
    const [, , , , id, , comment] = path.split(/[/?]/)
    if (path.startsWith('/review/v1/discussions?')) return add(body.body, body.place ?? null)
    const at = world.all.findIndex((it) => it.id === id)
    const found = world.all[at]
    if (method === 'PUT' && path.split('?')[0].endsWith(id)) return (world.all[at] = { ...found, resolved: body.resolved })
    const made = { id: comment && method === 'PUT' ? comment : `${++last}`, author: 'Anna', mine: true, body: body?.body, created_at: '' }
    const others = found.comments.filter((it) => it.id !== comment)
    world.all[at] = { ...found, comments: method === 'DELETE' ? others : [...others, made] }
    if (!world.all[at].comments.length) world.all.splice(at, 1)
    return method === 'DELETE' ? null : made
  }
  const at: At = {
    system: {
      providers: async () => [],
      async ask(_, path, __, asked) {
        if (!asked) {
          world.asked++
          if (!world.reads) return refused('Too often.', 429)()
          return Response.json({ me: 'Anna', may: { comment: true, resolve: true }, base: 'https://git.example.com', discussions: world.all })
        }
        world.writes++
        const done = () => change(asked.method, path, asked.body as never)
        const behaviour = world.next.shift()
        return behaviour ? behaviour(done) : Response.json(done())
      },
    },
    provider: { pkg: 'git', name: 'Git', addresses: [], projects: true, reviews: true, graph: false, discussions: true, commits: true, merging: false },
    address: 'https://git.example.com/1',
  }
  let now = 1_000_000
  const clock: Clock = {
    now: () => now,
    async wait(ms) {
      world.waited.push(ms)
      now += ms
      world.meanwhile()
    },
    seen: () => world.seen(),
  }
  return { world, add, at, clock }
}

async function open(drafts = new Drafts(null, '')) {
  const made = provider()
  const talk = new Talk(made.at, drafts, made.clock)
  await talk.refresh()
  const write = (more: Partial<Draft> = {}) => {
    const draft: Draft = { id: `d${drafts.list().length}`, kind: 'start', place: place(3), discussion: null, comment: null, body: 'Why?', sent: null, ...more }
    drafts.put(draft)
    return draft.id
  }
  const status = (id: string) => statusOf(talk.snapshot(), drafts.get(id)!)?.kind ?? null
  const bodies = () => talk.snapshot().list!.discussions.map((it) => it.comments.map(({ body }) => body).join('|'))
  return { ...made, drafts, talk, write, status, bodies }
}

describe('sending', () => {
  it('sends once, and the draft is gone', async () => {
    const { world, talk, drafts, write, status, bodies } = await open()
    const id = write()
    const sent = talk.send(id)
    expect(status(id)).toBe('sending')
    await Promise.all([sent, talk.send(id)])
    expect([world.writes, drafts.list().length, bodies()]).toEqual([1, 0, ['Why?']])
    expect(talk.snapshot().sending.size).toBe(0)
  })

  it('finds a comment that arrived without an answer', async () => {
    const { world, talk, drafts, add, write, bodies } = await open()
    // The same text from before, and by someone else, isn't it.
    add('Why?', place(3))
    add('Why?', place(3), false)
    await talk.refresh()
    world.next = [(done) => (done(), lost())]
    await talk.send(write())
    expect([world.writes, drafts.list().length, bodies().length]).toEqual([1, 0, 3])
  })

  it('takes texts that the service changed a little', async () => {
    const { world, talk, drafts, add, write } = await open()
    world.next = [() => (add('One\r\ntwo', place(3)), lost())]
    await talk.send(write({ body: 'One\ntwo  \n' }))
    expect(drafts.list()).toEqual([])
  })

  it('looks for a while before it says that it isn’t there, and again before it sends', async () => {
    const { world, talk, drafts, add, write, status } = await open()
    add('Why?', place(9))
    await talk.refresh()
    world.next = [lost]
    const id = write()
    await talk.send(id)
    expect([status(id), world.waited, drafts.get(id)?.body]).toEqual(['missing', [3000, 8000], 'Why?'])
    // It arrives very late, before the user sends it again.
    add('Why?', place(3))
    await talk.send(id)
    expect([world.writes, drafts.list()]).toEqual([1, []])
  })

  it('sends again what isn’t there', async () => {
    const { world, talk, drafts, write, bodies } = await open()
    world.next = [lost]
    const id = write()
    await talk.send(id)
    await talk.send(id)
    expect([world.writes, bodies(), drafts.list()]).toEqual([2, ['Why?'], []])
  })

  it('doesn’t offer to send again while it can’t look', async () => {
    const { world, talk, write, status, drafts } = await open()
    world.next = [(done) => (done(), (world.reads = false), lost())]
    const id = write()
    await talk.send(id)
    expect(talk.snapshot().sending.get(id)).toEqual({ kind: 'unclear', said: 'Too often.', connect: null })
    await talk.send(id)
    expect([world.writes, status(id)]).toEqual([1, 'unclear'])
    world.reads = true
    await talk.refresh()
    expect(drafts.list()).toEqual([])
  })

  it('keeps the text of a refused one, and says why', async () => {
    const { world, talk, write, drafts } = await open()
    world.next = [refused('No.')]
    const id = write()
    await talk.send(id)
    expect(talk.snapshot().sending.get(id)).toMatchObject({ kind: 'refused', said: 'No.' })
    expect(drafts.get(id)).toMatchObject({ body: 'Why?', sent: null })
    await talk.send(id)
    expect(drafts.list()).toEqual([])
  })

  it('doesn’t take one comment for two', async () => {
    const { world, talk, write, drafts, add } = await open()
    const { id: discussion } = add('Question', null, false)
    await talk.refresh()
    world.next = [(done) => (done(), lost()), lost]
    const ids = [write({ kind: 'reply', discussion, body: '+1' }), write({ kind: 'reply', discussion, body: '+1' })]
    await Promise.all(ids.map((id) => talk.send(id)))
    expect(drafts.list()).toHaveLength(1)
    await talk.send(drafts.list()[0].id)
    expect(talk.snapshot().list!.discussions[0].comments.map(({ body }) => body)).toEqual(['Question', '+1', '+1'])
  })

  it('gives the new text to a comment that arrived after all', async () => {
    const { world, talk, write, drafts, add, bodies } = await open()
    world.next = [lost, lost]
    const [id, same] = [write(), write({ place: place(9) })]
    for (const it of [id, same]) {
      await talk.send(it)
      talk.reopen(it)
    }
    add('Why?', place(3))
    add('Why?', place(9))
    // Known already when they're sent.
    await talk.refresh()
    drafts.put({ ...drafts.get(id)!, body: 'Why not?' })
    await talk.send(id)
    await talk.send(same)
    expect([bodies(), drafts.list()]).toEqual([['Why not?', 'Why?'], []])
    expect(world.writes).toBe(3)
  })

  it('doesn’t take an answer for looking when a newer asking failed', async () => {
    const { world, talk, write, add, drafts, at } = await open()
    world.next = [lost]
    const id = write()
    await talk.send(id)
    add('Why?', place(3))
    const { ask } = at.system
    let answer = () => {}
    at.system.ask = async (...asked) => {
      at.system.ask = ask
      await new Promise<void>((done) => (answer = done))
      return ask(...asked)
    }
    const sent = talk.send(id)
    await settle()
    world.reads = false
    await talk.refresh()
    world.reads = true
    answer()
    await sent
    expect([world.writes, drafts.list()]).toEqual([1, []])
  })

  it('looks for what an earlier page or another tab sent', async () => {
    const drafts = new Drafts(null, '')
    const sent = { at: 1_000_000, before: [] }
    const { world, add, write, status, talk } = await open(drafts)
    const [arrives, stays] = [write({ sent }), write({ body: 'Other', sent })]
    world.meanwhile = () => world.waited.length === 2 && add('Why?', place(3))
    await talk.refresh()
    expect(status(stays)).toBe('looking')
    await talk.send(stays)
    expect(world.writes).toBe(0)
    for (let turn = 0; turn < 100; turn++) await Promise.resolve().then(() => new Promise((done) => setTimeout(done, 0)))
    expect([drafts.get(arrives), status(stays)]).toEqual([null, 'missing'])
  })
})

describe('looking', () => {
  it('waits until the page is in sight', async () => {
    const { world, talk, write, status } = await open()
    let show = () => {}
    world.next = [lost]
    world.seen = () => new Promise((done) => (show = done))
    const id = write()
    const sent = talk.send(id)
    await settle()
    expect([world.asked, status(id)]).toEqual([1, 'looking'])
    world.seen = () => Promise.resolve()
    show()
    await sent
    expect([world.asked, status(id)]).toEqual([4, 'missing'])
  })

  it('ends with the page, and the next one goes on', async () => {
    const { world, talk, write, status, add, drafts } = await open()
    world.next = [lost]
    world.meanwhile = () => talk.stop()
    const id = write()
    await talk.send(id)
    // Also what's looked for again and again.
    await talk.refresh()
    await settle()
    expect([world.asked, status(id)]).toEqual([3, 'looking'])
    world.meanwhile = () => {}
    add('Why?', place(3))
    talk.start()
    await settle()
    expect([world.writes, drafts.list()]).toEqual([1, []])
  })
})

describe('other changes', () => {
  it('edits and answers', async () => {
    const { talk, add, write, bodies, world, drafts } = await open()
    const { id: discussion, comments } = add('Tpyo', null)
    await talk.refresh()
    world.next = [(done) => (done(), lost())]
    await talk.send(write({ kind: 'edit', discussion, comment: comments[0].id, body: 'Typo' }))
    await talk.send(write({ kind: 'reply', discussion, body: 'Yes' }))
    expect(bodies()).toEqual(['Typo|Yes'])
    // Once more, also when that isn't answered.
    world.next = [(done) => (done(), lost())]
    await talk.send(write({ kind: 'edit', discussion, comment: comments[0].id, body: 'Typos' }))
    expect([bodies(), drafts.list()]).toEqual([['Yes|Typos'], []])
  })

  it('resolve at once, and go back with the reason when that fails', async () => {
    const { talk, add, world } = await open()
    add('Why?', null)
    await talk.refresh()
    const first = () => talk.snapshot().list!.discussions[0]
    world.next = [refused('No.')]
    const resolving = talk.resolve(first(), true)
    expect(first().resolved).toBe(true)
    await resolving
    expect([first().resolved, talk.snapshot().problems.get('t1')?.said]).toEqual([false, 'No.'])
    world.next = [(done) => (done(), lost())]
    await talk.resolve(first(), true)
    expect([first().resolved, talk.snapshot().problems.size]).toEqual([true, 0])
  })

  it('delete a comment, and the discussion with its last one', async () => {
    const { talk, add, bodies, world } = await open()
    const added = add('Why?', null)
    await talk.refresh()
    world.next = [lost]
    await talk.erase(added, added.comments[0])
    expect([bodies(), talk.snapshot().problems.size]).toEqual([['Why?'], 1])
    await talk.erase(added, added.comments[0])
    expect(bodies()).toEqual([])
  })

  it('aren’t undone by an answer from before them', async () => {
    const { talk, write, bodies } = await open()
    const asked = talk.refresh()
    await talk.send(write())
    await asked
    expect(bodies()).toEqual(['Why?'])
  })
})
