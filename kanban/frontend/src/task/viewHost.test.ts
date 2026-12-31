import { MODAL_OPEN, TASK_VIEW_CONTEXT, type TaskViewContext } from '@brxsys/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createViewHost } from './viewHost'

const context = (title: string): TaskViewContext => ({ task: { id: 7, board_id: 3, title }, metadata: { mr: '1' } })

beforeEach(() => vi.resetModules())
afterEach(() => vi.unstubAllGlobals())

/** The client in a frame of that name, whose messages go to `take`. */
async function pageIn(name: string, take: (data: unknown, port: MessagePort | undefined) => void) {
  const parent = { postMessage: (data: unknown, _origin: string, ports?: MessagePort[]) => take(data, ports?.[0]) }
  vi.stubGlobal('window', { name, parent, location: { origin: 'https://example.com', href: 'https://example.com/pkg/demo/task' } })
  return import('@brxsys/client')
}

it('tells the page its task, and each change', async () => {
  const host = createViewHost(context('Before'), vi.fn())
  const view = (await pageIn('brxsys-task-view-1', host.take)).getTaskView()!
  const heard = vi.fn()
  const stop = view.onChange(heard)
  expect(await view.context()).toEqual(context('Before'))

  host.show(context('Before'))
  host.show(context('After'))
  await vi.waitFor(() => expect(heard).toHaveBeenCalled())
  expect(heard.mock.calls).toEqual([[context('After')]])
  expect(await view.context()).toEqual(context('After'))

  stop()
  host.show(context('Later'))
  await vi.waitFor(async () => expect(await view.context()).toEqual(context('Later')))
  expect(heard).toHaveBeenCalledTimes(1)
  host.close()
})

it('is no view of a task in another frame', async () => {
  expect((await pageIn('brxsys-ui-1', vi.fn())).getTaskView()).toBeNull()
})

it('passes only the opening of modals on', async () => {
  const pass = vi.fn((request: { id: string }, port: MessagePort) => port.postMessage({ type: 'brxsys:modal-closed', id: request.id, result: 1 }))
  const host = createViewHost(context('Task'), pass)
  const { openModal } = await pageIn('brxsys-task-view-1', host.take)
  expect(await openModal('/pkg/demo/modal')).toEqual({ result: 1 })
  expect(pass.mock.calls[0][0]).toMatchObject({ type: MODAL_OPEN, url: 'https://example.com/pkg/demo/modal' })
})

it('leaves other messages alone', () => {
  const pass = vi.fn()
  const host = createViewHost(context('Task'), pass)
  const port = { postMessage: vi.fn(), close: vi.fn() } as unknown as MessagePort
  for (const data of [null, 'x', 7, [], {}, { type: 'brxsys:token-request', id: '1' }, { type: 'brxsys:modal-close' }, { type: TASK_VIEW_CONTEXT }, { type: TASK_VIEW_CONTEXT, id: 1 }]) {
    host.take(data, port)
  }
  host.take({ type: TASK_VIEW_CONTEXT, id: '1' }, undefined)
  host.take({ type: MODAL_OPEN, id: '1' }, undefined)
  expect(port.postMessage).not.toHaveBeenCalled()
  expect(pass).not.toHaveBeenCalled()
})
