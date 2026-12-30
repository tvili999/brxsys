import { session } from './session'

export type Kind = 'text' | 'secret' | 'file' | 'totp'

export type Field = {
  id: string
  name: string
  kind: Kind | 'unknown'
  /** Text fields' value; secrets and files are fetched on their own. */
  value?: string
  file?: { name: string; type: string; size: number }
}

export type Entry = {
  id: string
  name: string
  shared: boolean
  /** A shared entry the user has a personal one of the same name for, which is used instead. */
  overridden: boolean
  folder_id: number | null
  description: string
  fields: Field[]
  created_at: string
  updated_at: string
}

export type Folder = {
  id: number
  parent_id: number | null
  name: string
}

/** An entry that deletes itself. */
export type TemporaryEntry = {
  id: string
  description: string
  fields: Field[]
  created_at: string
  expires_at: string
}

/** An entry as the UI in the chat shows it: an ordinary one has a `name`, a temporary one `expires_at`. */
export type ShownEntry = {
  id: string
  name?: string
  description: string
  fields: Field[]
  expires_at?: string
}

/** A field as it's saved: without a value or file, an existing field (`id`) keeps its own. */
export type FieldInput = {
  id?: string
  name: string
  kind: Kind
  value?: string
  file?: { name: string; type: string; content: string }
}

export type EntryInput = {
  name: string
  shared: boolean
  folder_id?: number | null
  description: string
  fields: FieldInput[]
}

/** What the agent hears of a form, and the conversation keeps: never a value. Made by the vault. */
export type RequestAnswer =
  | { status: 'declined' }
  | { status: 'saved'; entry: string; fields: { name: string; type: string }[]; expires_at?: string }

/** What a form saved: a temporary entry when its answer has `expires_at`. */
export type SavedRequest = { id: string; answer: RequestAnswer & { status: 'saved' } }

/** The largest file a field can have, in bytes. */
export const MAX_FILE = 1024 * 1024

export class ApiError extends Error {
  status: number

  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

async function call(path: string, init?: RequestInit): Promise<Response> {
  const response = await session.fetch(`api/${path}`, init)
  if (!response.ok) {
    let message = `request failed (${response.status})`
    try {
      const data = (await response.json()) as { error?: string }
      if (data.error) message = data.error
    } catch {
      // Not JSON: keep the status.
    }
    throw new ApiError(response.status, message)
  }
  return response
}

/** Calls the backend at `api/<path>` as the signed-in user, sending and reading JSON. */
export async function api<T = void>(
  path: string,
  { method = 'GET', body }: { method?: string; body?: unknown } = {},
): Promise<T> {
  const response = await call(path, {
    method,
    headers: body === undefined ? undefined : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (response.status === 204) return undefined as T
  return (await response.json()) as T
}

/** A text or secret field's value; `path` is its entry's, e.g. `entries/<id>`. */
export async function fieldValue(path: string, field: Field): Promise<string> {
  const { value } = await api<{ value: string }>(`${path}/fields/${field.id}`)
  return value
}

export type IssuedCode = { code: string; expires_in: number; period: number }

export const oneTimeCode = (path: string, fieldId: string) => api<IssuedCode>(`${path}/fields/${fieldId}`)

export async function setupKey(path: string, fieldId: string): Promise<string> {
  const answer = await api<{ setup_key: string }>(`${path}/fields/${fieldId}/setup-key`)
  return answer.setup_key
}

/** Saves a file field's file through the browser. */
export async function downloadFile(path: string, field: Field) {
  const response = await call(`${path}/fields/${field.id}`)
  const url = URL.createObjectURL(await response.blob())
  const link = document.createElement('a')
  link.href = url
  link.download = field.file?.name ?? field.name
  link.click()
  // Revoked once the download has taken it.
  setTimeout(() => URL.revokeObjectURL(url), 1000)
}

/** A file's contents as base64, as the API takes them. */
export function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ''))
    reader.onerror = () => reject(reader.error ?? new Error("couldn't read the file"))
    reader.readAsDataURL(file)
  })
}

export const isGone = (err: unknown) => err instanceof ApiError && err.status === 404

export function errorMessage(err: unknown) {
  return err instanceof Error ? err.message : String(err)
}
