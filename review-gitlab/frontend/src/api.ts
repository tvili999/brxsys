import { session } from './session'

/** The user's own account at a server. */
export type Account = { username: string; name: string; expires_at: string | null }

export type Server = {
  id: number
  name: string
  address: string
  /** How many users have an account connected. */
  accounts: number
  account: Account | null
}

export type ServerForm = { name: string; address: string }

/** The package said no, in a sentence for people. */
export class ApiError extends Error {
  readonly status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

async function request<T = void>(method: string, path: string, body?: unknown): Promise<T> {
  let response: Response
  try {
    response = await session.fetch(`api/${path}`, {
      method,
      ...(body !== undefined && { headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }),
    })
  } catch {
    throw new ApiError(0, 'brxsys doesn’t answer. Try again in a moment.')
  }
  if (response.ok) return (response.status === 204 ? undefined : await response.json()) as T
  const answer = (await response.json().catch(() => null)) as { error?: string } | null
  throw new ApiError(response.status, answer?.error ?? `The GitLab package doesn’t answer (error ${response.status}).`)
}

export const api = {
  servers: () => request<Server[]>('GET', 'servers'),
  add: (form: ServerForm) => request('POST', 'servers', form),
  change: (id: number, form: ServerForm) => request('PUT', `servers/${id}`, form),
  remove: (id: number) => request('DELETE', `servers/${id}`),
  test: (address: string) => request('POST', 'servers/test', { address }),
  /** `address` is the one the user sees: the token is sent only there. */
  connect: ({ id, address }: Server, token: string) => request('PUT', `servers/${id}/account`, { address, token }),
  disconnect: (id: number) => request('DELETE', `servers/${id}/account`),
}

export const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err))
