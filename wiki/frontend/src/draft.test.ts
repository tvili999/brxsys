import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Page } from './api'
import { PageDraft, type Base } from './draft'

const pageAt = (version: number, content: string, title = 'Home', by = 'bob'): Page => ({
  id: 1,
  parent_id: null,
  position: 0,
  title,
  content,
  version,
  created_by: 'alice',
  created_at: '',
  updated_by: by,
  updated_at: '',
  path: [],
  subpages: [],
})

/** A server with the page, which refuses saves on another version than its own. */
class Server {
  page = pageAt(1, 'start')
  saves: Base[] = []
  /** Answers the next save with this instead. */
  failure: { message: string; status?: number } | null = null
  /** Holds answers back until called. */
  hold = false
  release: () => void = () => {}

  readonly save = async (_id: number, save: Base): Promise<Page> => {
    this.saves.push(save)
    const { failure } = this
    this.failure = null
    let answer: () => Page
    if (failure) {
      answer = () => {
        throw failure
      }
    } else if (save.version !== this.page.version) {
      const current = this.page
      answer = () => {
        throw { message: 'changed', status: 409, current }
      }
    } else {
      const saved = (this.page = pageAt(save.version + 1, save.content, save.title, 'alice'))
      answer = () => saved
    }
    if (this.hold) await new Promise<void>((resolve) => (this.release = resolve))
    return answer()
  }

  /** Someone else's change. */
  change(content: string, title = this.page.title) {
    return (this.page = pageAt(this.page.version + 1, content, title))
  }
}

let server: Server
let kept: unknown
const start = () => {
  const { version, title, content } = server.page
  const base = { version, title, content }
  return new PageDraft(1, base, base, { save: server.save, keep: (_id, value) => (kept = value), delay: 100, retry: 1000 })
}

beforeEach(() => {
  vi.useFakeTimers()
  server = new Server()
  kept = undefined
})
afterEach(() => {
  vi.useRealTimers()
})

describe('saving', () => {
  it('saves once typing pauses, on the version of the save before', async () => {
    const draft = start()
    draft.edit({ content: 'a' })
    await vi.advanceTimersByTimeAsync(60)
    draft.edit({ content: 'ab' })
    await vi.advanceTimersByTimeAsync(60)
    expect(server.saves).toEqual([])
    expect(draft.getState().status).toBe('unsaved')
    expect(kept).toEqual({ base: { version: 1, title: 'Home', content: 'start' }, text: { title: 'Home', content: 'ab' } })
    await vi.advanceTimersByTimeAsync(60)
    expect(draft.getState().status).toBe('saved')
    expect(kept).toBeNull()
    draft.edit({ content: 'abc' })
    await draft.flush()
    expect(server.saves.map(({ version, content }) => [version, content])).toEqual([
      [1, 'ab'],
      [2, 'abc'],
    ])
  })

  it('saves what’s typed during a save after it', async () => {
    const draft = start()
    server.hold = true
    draft.edit({ content: 'a' })
    await vi.advanceTimersByTimeAsync(100)
    draft.edit({ content: 'ab' })
    expect(draft.getState().status).toBe('saving')
    server.hold = false
    server.release()
    await vi.advanceTimersByTimeAsync(0)
    expect(draft.unsaved).toBe(true)
    await vi.advanceTimersByTimeAsync(100)
    expect(server.page.content).toBe('ab')
    expect(draft.getState()).toMatchObject({ status: 'saved', conflict: null })
  })

  it('never saves an empty title, but still the text', async () => {
    const draft = start()
    draft.edit({ title: '  ' })
    await draft.flush()
    expect(server.saves).toEqual([])
    draft.edit({ content: 'a' })
    await draft.flush()
    expect(server.saves).toEqual([{ version: 1, title: 'Home', content: 'a' }])
    expect(draft.getState().text.title).toBe('  ')
    draft.tidyTitle()
    expect(draft.getState().text.title).toBe('Home')
  })

  it('keeps the text and tries again when the server can’t be reached', async () => {
    const draft = start()
    server.failure = { message: 'Failed to fetch' }
    draft.edit({ content: 'a' })
    await draft.flush()
    expect(draft.getState()).toMatchObject({ status: 'failed', problem: 'Failed to fetch', text: { content: 'a' } })
    expect(kept).not.toBeNull()
    await vi.advanceTimersByTimeAsync(1000)
    expect(draft.getState().status).toBe('saved')
    expect(server.page.content).toBe('a')
  })

  it('doesn’t send text again that was refused', async () => {
    const draft = start()
    server.failure = { message: 'too long', status: 400 }
    draft.edit({ content: 'a' })
    await draft.flush()
    await vi.advanceTimersByTimeAsync(60_000)
    expect(server.saves.length).toBe(1)
    expect(draft.getState().status).toBe('failed')
  })
})

describe('others’ changes', () => {
  it('show when nothing is unsaved', () => {
    const draft = start()
    draft.incoming(server.change('theirs', 'New name'))
    expect(draft.getState()).toMatchObject({ status: 'saved', text: { title: 'New name', content: 'theirs' }, base: { version: 2 } })
    // An older answer that comes late changes nothing.
    draft.incoming(pageAt(1, 'start'))
    expect(draft.getState().text.content).toBe('theirs')
  })

  it('are a conflict with unsaved text, which stays and isn’t saved', async () => {
    const draft = start()
    draft.edit({ content: 'mine' })
    draft.incoming(server.change('theirs'))
    draft.edit({ content: 'mine too' })
    await vi.advanceTimersByTimeAsync(60_000)
    await draft.flush()
    expect(server.saves).toEqual([])
    expect(draft.getState()).toMatchObject({ status: 'conflict', text: { content: 'mine too' }, conflict: { content: 'theirs' } })
    expect(kept).not.toBeNull()
  })

  it('are found by the save when nobody told', async () => {
    const draft = start()
    server.change('theirs')
    draft.edit({ content: 'mine' })
    await draft.flush()
    expect(server.page.content).toBe('theirs')
    expect(draft.getState()).toMatchObject({ status: 'conflict', text: { content: 'mine' } })
  })

  it('can be loaded, or saved over', async () => {
    const first = start()
    first.edit({ content: 'mine' })
    first.incoming(server.change('theirs'))
    first.takeTheirs()
    expect(first.getState()).toMatchObject({ status: 'saved', text: { content: 'theirs' }, conflict: null })

    first.edit({ content: 'mine' })
    first.incoming(server.change('theirs again'))
    await first.saveMine()
    expect(first.getState()).toMatchObject({ status: 'saved', conflict: null })
    expect(server.page).toMatchObject({ content: 'mine', version: 4 })
  })

  it('that come while saving over them are a conflict again', async () => {
    const draft = start()
    draft.edit({ content: 'mine' })
    draft.incoming(server.change('theirs'))
    server.change('newer')
    await draft.saveMine()
    expect(server.page.content).toBe('newer')
    expect(draft.getState()).toMatchObject({ status: 'conflict', conflict: { content: 'newer' }, text: { content: 'mine' } })
  })

  it('aren’t a conflict when only the page’s place changed, or both wrote the same', async () => {
    const draft = start()
    draft.edit({ content: 'mine' })
    draft.incoming(server.change('start'))
    expect(draft.getState().status).toBe('unsaved')
    await vi.advanceTimersByTimeAsync(100)
    expect(server.page).toMatchObject({ content: 'mine', version: 3 })

    draft.edit({ content: 'both' })
    draft.incoming(server.change('both'))
    expect(draft.getState()).toMatchObject({ status: 'saved', base: { version: 4 } })
  })

  it('told during a save are its own, or looked at after it', async () => {
    const draft = start()
    server.hold = true
    draft.edit({ content: 'mine' })
    const saved = draft.flush()
    // The live update of this very save comes before its answer.
    draft.incoming(server.page)
    server.release()
    await saved
    expect(draft.getState()).toMatchObject({ status: 'saved', conflict: null })

    draft.edit({ content: 'mine 2' })
    const again = draft.flush()
    draft.edit({ content: 'mine 3' })
    draft.incoming(server.change('theirs'))
    server.release()
    await again
    expect(draft.getState()).toMatchObject({ status: 'conflict', text: { content: 'mine 3' }, conflict: { content: 'theirs' } })
  })
})

it('keeps the text of a page that was deleted, and saves it once it’s restored', async () => {
  const draft = start()
  server.failure = { message: 'deleted', status: 404 }
  draft.edit({ content: 'mine' })
  await draft.flush()
  await vi.advanceTimersByTimeAsync(60_000)
  expect(draft.getState()).toMatchObject({ status: 'deleted', text: { content: 'mine' } })
  expect(draft.unsaved).toBe(true)
  draft.incoming(server.change('start'))
  await vi.advanceTimersByTimeAsync(100)
  expect(server.page.content).toBe('mine')
  expect(draft.getState().status).toBe('saved')
})

it('takes up unsaved text from before a reload on the version it was based on', async () => {
  server.change('theirs')
  const base = { version: 1, title: 'Home', content: 'start' }
  const draft = new PageDraft(1, base, { title: 'Home', content: 'mine' }, { save: server.save, delay: 100 })
  draft.incoming(server.page)
  expect(draft.getState()).toMatchObject({ status: 'conflict', text: { content: 'mine' }, conflict: { content: 'theirs' } })
})
