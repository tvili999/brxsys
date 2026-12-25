import { session } from './session'

/** A page as the tree has it. */
export type TreePage = {
  id: number
  parent_id: number | null
  position: number
  title: string
  version: number
  updated_at: string
  depth: number
}

export type PageRef = { id: number; title: string }

export type Page = {
  id: number
  parent_id: number | null
  position: number
  title: string
  content: string
  /** What a save names as its base. */
  version: number
  created_by: string
  created_at: string
  updated_by: string
  updated_at: string
  path: PageRef[]
  subpages: PageRef[]
}

export type StoredFile = { id: number; filename: string; content_type: string; size: number }

/** Who changed which page, as the live stream tells it. */
export type PageEvent = { page_id: number; kind: string; version: number; by: string }

/** A call the backend refused. */
export class ApiError extends Error {
  readonly status: number
  /** The page as it is now, when a save was refused because it changed. */
  readonly current: Page | null

  constructor(message: string, status: number, current: Page | null = null) {
    super(message)
    this.status = status
    this.current = current
  }
}

/** Calls the backend as the signed-in user; paths are relative to wherever the app is served. */
async function request<T>(path: string, init?: RequestInit & { json?: unknown }): Promise<T> {
  const { json, ...rest } = init ?? {}
  const response = await session.fetch(`api/${path}`, {
    ...rest,
    headers: json === undefined ? rest.headers : { 'content-type': 'application/json', ...rest.headers },
    body: json === undefined ? rest.body : JSON.stringify(json),
  })
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string; current?: Page } | null
    throw new ApiError(body?.error ?? `request failed (${response.status})`, response.status, body?.current)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}

const send = <T>(method: string, path: string, json?: unknown) => request<T>(path, { method, json })

export const api = {
  tree: () => request<{ pages: TreePage[] }>('tree').then((tree) => tree.pages),
  page: (id: number) => request<Page>(`pages/${id}`),
  create: (title: string, parentId: number | null) => send<Page>('POST', 'pages', { title, parent_id: parentId }),
  save: (id: number, save: { version: number; title: string; content: string }) => send<Page>('PATCH', `pages/${id}`, save),
  move: (id: number, parentId: number | null, index: number) =>
    send<Page>('POST', `pages/${id}/move`, { parent_id: parentId, index }),
  delete: (id: number) => send<void>('DELETE', `pages/${id}`),
}

/** The largest file the wiki takes, as the backend's `MAX_SIZE`: 200 MiB. */
const MAX_UPLOAD_BYTES = 200 * 1024 * 1024

/** Uploads a file, telling how far it got (0 to 1) as it goes. */
export async function upload(file: File, onProgress: (done: number) => void): Promise<StoredFile> {
  if (file.size > MAX_UPLOAD_BYTES) {
    throw new Error(`“${file.name || 'The file'}” is too large: files can be at most ${MAX_UPLOAD_BYTES / 1024 / 1024} MB.`)
  }
  const token = await session.token()
  return new Promise((resolve, reject) => {
    // fetch can't tell upload progress; XMLHttpRequest can.
    const xhr = new XMLHttpRequest()
    xhr.open('POST', `api/files?filename=${encodeURIComponent(file.name || 'pasted')}`)
    if (token) xhr.setRequestHeader('Authorization', `Bearer ${token}`)
    xhr.setRequestHeader('content-type', file.type || 'application/octet-stream')
    xhr.upload.onprogress = (event) => event.lengthComputable && onProgress(event.loaded / event.total)
    xhr.onload = () => {
      let answer: (StoredFile & { error?: string }) | null = null
      try {
        answer = JSON.parse(xhr.responseText)
      } catch {
        // Not from the backend, e.g. a proxy's error page.
      }
      if (xhr.status >= 200 && xhr.status < 300 && answer) resolve(answer)
      else reject(new Error(answer?.error ?? `upload failed (${xhr.status})`))
    }
    xhr.onerror = () => reject(new Error('the upload failed'))
    xhr.send(file)
  })
}

/** A file's bytes as a blob URL, fetched with the user's token; kept for the page's life. */
const blobs = new Map<number, Promise<{ url: string; type: string }>>()
export function fileBlob(id: number) {
  let blob = blobs.get(id)
  if (!blob) {
    blob = session.fetch(`api/files/${id}`).then(async (response) => {
      if (!response.ok) throw new Error(`couldn't load the file (${response.status})`)
      const bytes = await response.blob()
      return { url: URL.createObjectURL(bytes), type: bytes.type }
    })
    blob.catch(() => blobs.delete(id))
    blobs.set(id, blob)
  }
  return blob
}

/**
 * Follows every change until `signal` aborts, reconnecting when the stream breaks off. `onEvent`
 * gets each change, and `null` when some may have been missed (every (re)connect starts with
 * that): reload then.
 */
export async function watch(onEvent: (event: PageEvent | null) => void, signal: AbortSignal) {
  let retryMs = 1000
  while (!signal.aborted) {
    try {
      const response = await session.fetch('api/events/stream', { signal })
      if (!response.ok || !response.body) throw new Error(`stream failed (${response.status})`)
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader()
      let buffer = ''
      for (;;) {
        const { value, done } = await reader.read()
        if (done) break
        buffer += value.replace(/\r\n/g, '\n')
        let end: number
        while ((end = buffer.indexOf('\n\n')) !== -1) {
          const lines = buffer.slice(0, end).split('\n')
          buffer = buffer.slice(end + 2)
          const field = (name: string) => lines.find((line) => line.startsWith(`${name}:`))?.slice(name.length + 1).trim()
          const type = field('event')
          if (type === 'ready') retryMs = 1000
          if (type === 'ready' || type === 'resync') onEvent(null)
          else if (type === 'event') onEvent(JSON.parse(field('data') ?? 'null') as PageEvent)
        }
      }
    } catch {
      // Aborted, or the connection failed: retried below unless aborted.
    }
    if (signal.aborted) return
    await new Promise((resolve) => setTimeout(resolve, retryMs))
    retryMs = Math.min(retryMs * 2, 30_000)
  }
}
