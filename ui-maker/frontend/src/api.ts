import { session } from './session'

/** A UI as the backend has it (see `uis.rs`). */
export type View =
  | { state: 'making'; written: number; fixing: boolean }
  | {
      state: 'ready'
      design: number
      html: string
      can_go_back: boolean
      /** How many bytes there are of the fix the user asked for, while it's written. */
      fixing?: number
      /** The backend knows that the user answered it. */
      answered: boolean
      /** Why the last fix failed. */
      error?: string
    }
  /** `design` is the code that failed, if there's any. */
  | { state: 'failed'; error: string; design?: number }

/** What the user has fixed: the design they saw, what they say is wrong, and the errors it had. */
export type Complaint = { design: number; wrong: string; errors: string[] }

/** What the page needs from outside to show a UI. */
export type Api = {
  /** Null when there's no such UI, or it's another user's. */
  view: (reference: string) => Promise<View | null>
  /** Says that a design failed when it ran, so it's written again. */
  broken: (reference: string, design: number, error: string) => Promise<void>
  /** Makes one that failed again. */
  retry: (reference: string) => Promise<void>
  /** Has one that the user says something is wrong with written again. */
  fix: (reference: string, complaint: Complaint) => Promise<void>
  /** Shows the one again that `design` replaced. */
  back: (reference: string, design: number) => Promise<void>
  /** Says that the user answered it while it showed `design`, so it keeps that one. */
  answered: (reference: string, design: number) => Promise<void>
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
  fix: async (reference, complaint) => void (await call(reference, '/fix', complaint)),
  back: async (reference, design) => void (await call(reference, '/back', { design })),
  answered: async (reference, design) => void (await call(reference, '/answered', { design })),
  styles: async () => (await import('@brxsys/ui-kit/standalone.css?inline')).default,
}
