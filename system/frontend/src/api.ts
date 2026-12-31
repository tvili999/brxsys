export class ApiError extends Error {
  readonly status: number
  readonly failure: string | null

  constructor(status: number, message: string, failure: string | null = null) {
    super(message)
    this.status = status
    this.failure = failure
  }
}

export type ApiOptions = {
  method?: string
  body?: unknown
  token?: string | null
  signal?: AbortSignal
}

/** JSON fetch against the backend. Non-2xx responses throw ApiError with the server's `error` message. */
export async function apiFetch<T>(
  path: string,
  { method = 'GET', body, token, signal }: ApiOptions = {},
): Promise<T> {
  const headers: Record<string, string> = {}
  if (body !== undefined) headers['Content-Type'] = 'application/json'
  if (token) headers.Authorization = `Bearer ${token}`

  const res = await fetch(path, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    signal,
  })
  if (!res.ok) {
    const data = (await res.json().catch(() => null)) as { error?: string; failure?: string } | null
    throw new ApiError(res.status, data?.error ?? `HTTP ${res.status}`, data?.failure ?? null)
  }
  return (res.status === 204 ? undefined : await res.json()) as T
}
