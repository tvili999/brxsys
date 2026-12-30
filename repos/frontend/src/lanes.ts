import type { ProjectCommit, Ref } from './history'

export const DEFAULT_COLOR = 'accent'
export const COLORS = ['green', 'peach', 'blue', 'rose'] as const

export type Color = typeof DEFAULT_COLOR | (typeof COLORS)[number]

export type Lanes = readonly (Color | null)[]

export type Row = {
  commit: ProjectCommit
  refs: Ref[]
  lane: number
  color: Color
  above: Lanes
  below: Lanes
  joining: number[]
  leaving: number[]
}

type Line = { to: string; color: Color; isDrawn: boolean }

const NO_REFS: Ref[] = []

export type Start = { main: string | null; tips: Ref[] }

export class History {
  readonly rows: Row[] = []
  private readonly refsAt = new Map<string, Ref[]>()
  private readonly wanted = new Set<string>()
  private readonly seen = new Set<string>()
  private readonly lines: (Line | null)[] = []
  private readonly lastColors: Color[] = []
  private readonly hasMain: boolean

  constructor(refs: Ref[], { main, tips }: Start) {
    for (const ref of refs) this.refsAt.set(ref.commit, [...(this.refsAt.get(ref.commit) ?? []), ref])
    for (const { commit } of tips) this.wanted.add(commit)
    this.hasMain = main !== null
    if (main !== null) this.lines.push({ to: main, color: DEFAULT_COLOR, isDrawn: false })
  }

  get isWhole() {
    return this.wanted.size === 0
  }

  has(id: string) {
    return this.seen.has(id)
  }

  add(childrenFirst: ProjectCommit[]) {
    for (const commit of childrenFirst) {
      if (this.seen.has(commit.id) || !this.wanted.delete(commit.id)) continue
      this.seen.add(commit.id)
      for (const parent of commit.parents) if (!this.seen.has(parent)) this.wanted.add(parent)
      this.rows.push(this.draw(commit))
    }
  }

  private draw(commit: ProjectCommit): Row {
    const above = this.drawnLanes()
    const refs = this.refsAt.get(commit.id) ?? NO_REFS
    const ending = this.lines.flatMap((line, lane) => (line?.to === commit.id ? [lane] : []))
    const lane = ending[0] ?? this.freeLane()
    const color = this.lines[lane]?.color ?? this.colorFor(lane, refs[0]?.name ?? commit.id)
    const joining = ending.filter((other) => other !== lane && above[other] !== null)
    for (const other of ending) this.lines[other] = null
    this.lastColors[lane] = color

    const [first, ...merged] = commit.parents
    this.lines[lane] = first === undefined ? null : { to: first, color, isDrawn: true }
    const leaving = merged.map((parent) => this.leadTo(parent))
    return { commit, refs, lane, color, above, below: this.drawnLanes(), joining, leaving }
  }

  private leadTo(parent: string): number {
    const there = this.lines.findIndex((line) => line?.to === parent)
    if (there >= 0) {
      this.lines[there]!.isDrawn = true
      return there
    }
    const lane = this.freeLane()
    const color = this.colorFor(lane, this.refsAt.get(parent)?.[0].name ?? parent)
    this.lines[lane] = { to: parent, color, isDrawn: true }
    this.lastColors[lane] = color
    return lane
  }

  private freeLane(): number {
    const first = this.hasMain ? 1 : 0
    for (let lane = first; lane < this.lines.length; lane++) if (this.lines[lane] === null) return lane
    return Math.max(first, this.lines.length)
  }

  private colorFor(lane: number, name: string): Color {
    const near = [this.lines[lane - 1]?.color, this.lines[lane + 1]?.color, this.lastColors[lane]]
    const start = numberFrom(name)
    const inTurn = COLORS.map((_, at) => COLORS[(start + at) % COLORS.length])
    return inTurn.find((color) => !near.includes(color))!
  }

  private drawnLanes(): Lanes {
    const lanes = this.lines.map((line) => (line?.isDrawn ? line.color : null))
    while (lanes.length > 0 && lanes[lanes.length - 1] === null) lanes.pop()
    return lanes
  }
}

function numberFrom(name: string): number {
  let number = 0
  for (let at = 0; at < name.length; at++) number = (number * 31 + name.charCodeAt(at)) % 1_000_003
  return number
}

export const lanesOf = ({ lane, above, below }: Row) => Math.max(lane + 1, above.length, below.length)
