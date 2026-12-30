import { fields, Nonsense, text } from './contract'
import type { System } from './open'

export const LOOKUP_LABEL = 'brxsys.task-lookup=1'
const METADATA = 'mr'
const MOST_AT_ONCE = 100
const TIMEOUT_MS = 20_000

export type Task = { id: number; title: string; board: string; column: string; href: string }

export type TasksByReview = ReadonlyMap<string, Task[]>

export type TaskSource = { lookups: () => Promise<string[] | null>; ask: System['ask'] }

function readTask(pkg: string, data: unknown): Task {
  const from = fields(data)
  const root = `/pages/${pkg}/`
  const page = new URL(root.slice(0, -1) + text(from, 'path'), 'http://system')
  if (typeof from.id !== 'number' || page.origin !== 'http://system' || !page.pathname.startsWith(root)) throw new Nonsense()
  return { id: from.id, title: text(from, 'title'), board: text(from, 'board'), column: text(from, 'column'), href: page.pathname + page.search + page.hash }
}

function readFound(pkg: string, data: unknown, addresses: string[]): [string, Task[]][] {
  const tasks = fields(fields(data).tasks)
  return addresses.map((address) => {
    const own = tasks[address] ?? []
    if (!Array.isArray(own)) throw new Nonsense()
    return [address, own.map((task) => readTask(pkg, task))]
  })
}

export class Tasks {
  private found: TasksByReview = new Map()
  private readonly listeners = new Set<() => void>()
  private readonly lastAsked = new Map<string, number>()
  private asked = 0
  private readonly source: TaskSource

  constructor(source: TaskSource) {
    this.source = source
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.found

  async find(addresses: string[]) {
    if (addresses.length === 0) return
    const mine = ++this.asked
    addresses.forEach((address) => this.lastAsked.set(address, mine))
    const pkg = await this.source.lookups().then(
      (packages) => packages?.sort()[0],
      () => undefined,
    )
    const parts = Array.from({ length: Math.ceil(addresses.length / MOST_AT_ONCE) }, (_, at) => addresses.slice(at * MOST_AT_ONCE, (at + 1) * MOST_AT_ONCE))
    const answers = await Promise.all(parts.map((part) => (pkg === undefined ? noneOf(part) : this.ask(pkg, part).catch(() => noneOf(part)))))
    const found = new Map(this.found)
    for (const [address, tasks] of answers.flat()) if (this.lastAsked.get(address) === mine) found.set(address, tasks)
    this.found = found
    this.listeners.forEach((listener) => listener())
  }

  private async ask(pkg: string, values: string[]) {
    const response = await this.source.ask(pkg, '/task-lookup/v1/tasks', TIMEOUT_MS, { method: 'POST', body: { name: METADATA, values } })
    if (!response.ok) throw new Nonsense()
    return readFound(pkg, await response.json(), values)
  }
}

const noneOf = (addresses: string[]) => addresses.map((address): [string, Task[]] => [address, []])
