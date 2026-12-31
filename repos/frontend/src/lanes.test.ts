import { describe, expect, it } from 'vitest'
import type { ProjectCommit, Ref } from './history'
import { DEFAULT_COLOR, History, lanesOf } from './lanes'

function commits(...lines: string[]): ProjectCommit[] {
  return lines.map((line) => {
    const [id, ...parents] = line.split(' ')
    return { id, parents, author: 'Anna', created_at: '', message: id, added: null, removed: null, url: 'https://git.example.com/' }
  })
}

const branch = (name: string, commit: string): Ref => ({ kind: 'branch', name, commit })

function draw(refs: Record<string, string>, ...lines: string[]) {
  const all = Object.entries(refs).map(([name, commit]) => branch(name, commit))
  const history = new History(all, { main: refs.main ?? null, tips: all })
  history.add(commits(...lines))
  return history
}

const lanes = ({ rows }: History) => rows.map(({ commit, lane }) => `${commit.id}${lane}`).join(' ')
const rowOf = ({ rows }: History, id: string) => rows.find(({ commit }) => commit.id === id)!

describe('the lanes', () => {
  it('leave the left one to the default branch, also above its newest commit', () => {
    const history = draw({ main: 'm2', a: 'a2' }, 'a2 a1', 'a1 m1', 'm2 m1', 'm1')
    expect(lanes(history)).toBe('a21 a11 m20 m10')
    expect(rowOf(history, 'a2').below).toEqual([null, rowOf(history, 'a2').color])
    expect(rowOf(history, 'm2').color).toBe(DEFAULT_COLOR)
    expect(rowOf(history, 'm1')).toMatchObject({ joining: [1], below: [] })
  })

  it('stay with the default branch when others start from its newest commit', () => {
    const history = draw({ main: 'm1', a: 'a1', b: 'b1' }, 'b1 m1', 'a1 m1', 'm1')
    expect(lanes(history)).toBe('b11 a12 m10')
    expect(rowOf(history, 'a1').above[0]).toBeNull()
    expect(rowOf(history, 'm1').joining).toEqual([1, 2])
  })

  it('are used again once they’re free', () => {
    const history = draw({ main: 'm5' }, 'm5 m3 b1', 'b1 m3', 'm3 m1 a1', 'a1 m1', 'm1')
    expect(lanes(history)).toBe('m50 b11 m30 a11 m10')
    expect(rowOf(history, 'm5').leaving).toEqual([1])
    expect(Math.max(...history.rows.map(lanesOf))).toBe(2)
  })

  it('go on in the same colour along a branch, and in another one beside it', () => {
    const history = draw({ main: 'm1', a: 'a3', b: 'b2' }, 'b2 b1', 'a3 a2', 'a2 a1', 'b1 m1', 'a1 m1', 'm1')
    const color = (id: string) => rowOf(history, id).color
    expect(new Set(['a3', 'a2', 'a1'].map(color)).size).toBe(1)
    expect(color('b2')).toBe(color('b1'))
    expect(color('a3')).not.toBe(color('b2'))
  })

  it('show a branch that starts from another branch', () => {
    const history = draw({ main: 'm1', a: 'a3', b: 'b1' }, 'b1 a2', 'a3 a2', 'a2 m1', 'm1')
    expect(lanes(history)).toBe('b11 a32 a21 m10')
    expect(rowOf(history, 'a2').joining).toEqual([2])
  })

  it('show branches that are merged into one another', () => {
    const history = draw({ main: 'm4', long: 'l3' }, 'm4 m3 l3', 'l3 l2 m3', 'm3 m2 l2', 'l2 l1 m2', 'l1 m2', 'm2')
    expect(lanes(history)).toBe('m40 l31 m30 l21 l11 m20')
    expect(rowOf(history, 'l3').leaving).toEqual([0])
    expect(rowOf(history, 'm3').leaving).toEqual([1])
    expect(Math.max(...history.rows.map(lanesOf))).toBe(2)
  })

  it('show a merge of the default branch above it', () => {
    const history = draw({ main: 'm2', a: 'a2' }, 'a2 a1 m2', 'a1 m1', 'm2 m1', 'm1')
    expect(rowOf(history, 'a2')).toMatchObject({ above: [], leaving: [0] })
    expect(rowOf(history, 'a2').below[0]).toBe(DEFAULT_COLOR)
    expect(rowOf(history, 'm2').above[0]).toBe(DEFAULT_COLOR)
  })

  it('show a merge of three', () => {
    const history = draw({ main: 'm2' }, 'm2 m1 a b', 'b m1', 'a m1', 'm1')
    expect(rowOf(history, 'm2').leaving).toEqual([1, 2])
    expect(lanes(history)).toBe('m20 b2 a1 m10')
    expect(new Set(rowOf(history, 'm2').below).size).toBe(3)
  })

  it('end at a commit without parents, and never give the left one away', () => {
    const history = draw({ main: 'm1', site: 's1', old: 'o1' }, 'm1', 's1', 'o1')
    expect(lanes(history)).toBe('m10 s11 o11')
    expect(history.rows.map(({ below }) => below)).toEqual([[], [], []])
    expect(history.isWhole).toBe(true)
  })
})

describe('a history', () => {
  const everything = ['b1 a2', 'a3 a2 m2', 'm3 m2 a2', 'a2 a1', 'm2 m1 c1', 'c1 m1', 'a1 m1', 'm1']
  const refs = { main: 'm3', a: 'a3', b: 'b1' }

  it('stays as it’s drawn when a page is added, wherever that begins', () => {
    const whole = draw(refs, ...everything).rows
    for (let first = 0; first <= everything.length; first++) {
      const history = draw(refs, ...everything.slice(0, first))
      const before = structuredClone(history.rows)
      const kept = [...history.rows]
      expect(before).toEqual(whole.slice(0, first))
      history.add(commits(...everything.slice(first)))
      expect(history.rows).toEqual(whole)
      expect(history.rows.slice(0, first).every((row, at) => row === kept[at])).toBe(true)
    }
  })

  it('has lines that go on below what’s loaded', () => {
    const history = draw(refs, ...everything.slice(0, 3))
    expect(history.isWhole).toBe(false)
    expect(history.rows[2].below.filter((color) => color !== null).length).toBeGreaterThan(1)
  })

  it('leaves out commits that are on no branch, and what only they are built on', () => {
    const history = draw({ main: 'm2' }, 'trial m2 x1', 'm2 m1', 'x1 x0', 'x0 m1', 'm1')
    expect(lanes(history)).toBe('m20 m10')
  })

  it('has a commit once that’s on two pages', () => {
    const history = draw({ main: 'm3' }, 'm3 m2', 'm2 m1')
    history.add(commits('m2 m1', 'm1'))
    expect(lanes(history)).toBe('m30 m20 m10')
  })

  it('has only a branch when that’s picked', () => {
    const all = [branch('main', 'm2'), branch('a', 'a1')]
    const history = new History(all, { main: 'a1', tips: [all[1]] })
    history.add(commits('m2 m1', 'a1 m1', 'm1'))
    expect(lanes(history)).toBe('a10 m10')
  })

  it('can be empty', () => {
    const history = draw({}, 'x')
    expect(history.rows).toEqual([])
    expect(history.isWhole).toBe(true)
  })

  it('knows the branches and tags at each commit', () => {
    const all: Ref[] = [branch('main', 'm1'), branch('b', 'm1'), { kind: 'tag', name: 'v1', commit: 'm1' }]
    const history = new History(all, { main: 'm1', tips: all })
    history.add(commits('m1'))
    expect(history.rows[0].refs).toEqual(all)
  })
})
