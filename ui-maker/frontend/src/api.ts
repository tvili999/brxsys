import { session } from './session'

/** A UI as the backend has it (see `uis.rs`). */
export type View =
  | { state: 'making'; written: number; fixing: boolean }
  | { state: 'ready'; design: number; html: string }
  | { state: 'failed'; error: string }

/** What the page needs from outside to show a UI. */
export type Api = {
  /** Null when there's no such UI, or it's another user's. */
  view: (reference: string) => Promise<View | null>
  /** Says that a design failed when it ran, so it's written again. */
  broken: (reference: string, design: number, error: string) => Promise<void>
  /** Makes one that failed again. */
  retry: (reference: string) => Promise<void>
  /** The UI kit's styles, for the frame. */
  styles: () => Promise<string>
}

async function call(reference: string, action = '', body?: unknown): Promise<Response | null> {
  const init: RequestInit = action
    ? { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body ?? {}) }
    : {}
  const response = await session.fetch(`api/uis/${encodeURIComponent(reference)}${action}`, init)
  if (response.status === 404) return null
  if (!response.ok) throw new Error(`error ${response.status}`)
  return response
}

export const api: Api = {
  view: async (reference) => ((await (await call(reference))?.json()) as View | undefined) ?? null,
  broken: async (reference, design, error) => void (await call(reference, '/broken', { design, error })),
  retry: async (reference) => void (await call(reference, '/retry')),
  styles: async () => (await import('@brxsys/ui-kit/standalone.css?inline')).default,
}
