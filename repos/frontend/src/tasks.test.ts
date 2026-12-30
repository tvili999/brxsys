import { expect, it } from 'vitest'
import { Tasks, type TaskSource } from './tasks'

const review = (number: number) => `https://git.example.com/a/b/-/merge_requests/${number}`
const task = (id: number, more: object = {}) => ({ id, title: `Task ${id}`, board: 'Development', column: 'Review', done: false, path: `/#/board/2/task/${id}`, ...more })

function world(tasks: Record<string, unknown>, lookups: TaskSource['lookups'] = async () => ['kanban']) {
  const world = { tasks, lookups, asked: [] as { name: string; values: string[] }[], status: 200 }
  const found = new Tasks({
    lookups: () => world.lookups(),
    ask: async (pkg, path, _timeout, change) => {
      expect(`${change?.method} ${pkg}${path}`).toBe('POST kanban/task-lookup/v1/tasks')
      world.asked.push(change?.body as { name: string; values: string[] })
      return Response.json({ tasks: world.tasks }, { status: world.status })
    },
  })
  const ids = (number: number) => found.snapshot().get(review(number))?.map(({ id }) => id)
  return { world, found, ids }
}

it('finds the tasks of all merge requests in one call, in the kanban’s order', async () => {
  const { world: kanban, found, ids } = world({ [review(1)]: [task(7), task(3)], [review(2)]: [] })
  await found.find([review(1), review(2), review(3)])
  expect(kanban.asked).toEqual([{ name: 'mr', values: [review(1), review(2), review(3)] }])
  expect([ids(1), ids(2), ids(3)]).toEqual([[7, 3], [], []])
  expect(found.snapshot().get(review(1))![0]).toEqual({ id: 7, title: 'Task 7', board: 'Development', column: 'Review', href: '/pages/kanban/#/board/2/task/7' })
})

it('asks for no more at once than the kanban takes', async () => {
  const { world: kanban, found } = world({})
  await found.find(Array.from({ length: 230 }, (_, at) => review(at)))
  expect(kanban.asked.map(({ values }) => values.length)).toEqual([100, 100, 30])
  await found.find([])
  expect(kanban.asked).toHaveLength(3)
})

it('has none without the kanban, and when it stops', async () => {
  const { world: kanban, found, ids } = world({ [review(1)]: [task(7)] }, async () => [])
  await found.find([review(1)])
  expect([ids(1), kanban.asked]).toEqual([[], []])
  kanban.lookups = async () => ['kanban']
  await found.find([review(1)])
  expect(ids(1)).toEqual([7])
  kanban.status = 502
  await found.find([review(1)])
  expect(ids(1)).toEqual([])
  kanban.lookups = () => Promise.reject(new Error('down'))
  await found.find([review(1)])
  expect(ids(1)).toEqual([])
})

it('keeps the newest answer', async () => {
  const { world: kanban, found, ids } = world({ [review(1)]: [task(7)] })
  let late: (packages: string[]) => void = () => {}
  kanban.lookups = () => new Promise((done) => (late = done))
  const first = found.find([review(1)])
  kanban.lookups = async () => ['kanban']
  await found.find([review(1)])
  late([])
  await first
  expect(ids(1)).toEqual([7])
})

it('leads only to pages of the kanban', async () => {
  const { found, ids } = world({ [review(1)]: [task(7, { path: '/../../settings' })] })
  await found.find([review(1)])
  expect(ids(1)).toEqual([])
  const other = world({ [review(1)]: [task(7, { path: '.evil.example/' })] })
  await other.found.find([review(1)])
  expect(other.ids(1)).toEqual([])
})
